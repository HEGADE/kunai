package server

import (
	"context"
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"strconv"
	"strings"
	"sync"
	"time"

	"github.com/hegade/kunai/internal/checkpoint"
)

// checkpointManager captures a git snapshot of the working tree at the start of
// every turn (keyed by the turn's user-message Seq) and restores one on request, so
// a user can undo an agent turn's file changes. Snapshots live on git shadow refs;
// this only tracks which ref belongs to which turn, per live session.
type checkpointManager struct {
	mu   sync.Mutex
	byID map[string][]checkpointEntry

	// skipped says why a turn has NO checkpoint, so undo can say so instead of a
	// bare "no checkpoint". inflight is the one-capture-per-session guard; warned
	// keeps the oversize explanation to one log line per session.
	skipped  map[string]map[uint64]string
	inflight map[string]bool
	warned   map[string]bool

	// snap and survey are checkpoint.Capture and checkpoint.Survey, injectable so a
	// test can hold a capture open without a slow repository.
	snap   func(ctx context.Context, dir string, ref checkpoint.Ref, msg string) (checkpoint.Ref, error)
	survey func(dir string, n int) []checkpoint.DirSize
}

// captureTimeout bounds one pre-turn snapshot. The turn waits for it, since the
// snapshot has to be the state BEFORE the CLI can edit anything, and at the
// deadline the git children are KILLED rather than left running: a snapshot that
// finished after the turn had started would not be the pre-turn state anyway, and
// the old "proceed without waiting" left a `git add -A` over 90GB running in the
// background on every turn until the machine ran out of memory.
const captureTimeout = 20 * time.Second

// checkpointEntry maps a turn (its user-message Seq) to the pre-turn snapshot ref.
type checkpointEntry struct {
	Seq        uint64 `json:"seq"`
	Ref        string `json:"ref"`
	CapturedAt int64  `json:"captured_at"`
}

func newCheckpointManager() *checkpointManager {
	return &checkpointManager{
		byID:     map[string][]checkpointEntry{},
		skipped:  map[string]map[uint64]string{},
		inflight: map[string]bool{},
		warned:   map[string]bool{},
		snap:     checkpoint.Capture,
		survey:   checkpoint.Survey,
	}
}

// capture is the session's pre-turn hook: snapshot the working tree BEFORE the CLI
// gets the prompt, so the checkpoint is the true pre-turn state. It runs on the
// turn-start path, so it is bounded by captureTimeout and every way it can fail
// leaves the turn going with no checkpoint, recorded as such (skip). In the normal
// case the snapshot is done in tens of milliseconds. Only for git repos.
//
// One capture per session at a time: if one is still running when the next turn
// starts, the new turn is skipped rather than stacking a second git on the first.
func (m *checkpointManager) capture(id, cwd string, seq uint64) {
	if cwd == "" || !checkpoint.IsRepo(cwd) {
		return
	}
	m.mu.Lock()
	if m.inflight[id] {
		m.mu.Unlock()
		log.Printf("checkpoint: %s turn %d skipped: the previous snapshot is still running", id, seq)
		m.skip(id, seq, "the previous turn's snapshot was still running")
		return
	}
	m.inflight[id] = true
	m.mu.Unlock()
	defer func() {
		m.mu.Lock()
		delete(m.inflight, id)
		m.mu.Unlock()
	}()

	ctx, cancel := context.WithTimeout(context.Background(), captureTimeout)
	defer cancel()
	ref := checkpoint.RefFor(id, seq)
	_, err := m.snap(ctx, cwd, ref, fmt.Sprintf("kunai turn %d", seq))
	switch {
	case err == nil:
		m.record(id, seq, ref)
	case checkpoint.IsTooLarge(err):
		m.skip(id, seq, "the folder has too many new or changed files to snapshot; gitignore build output to get undo back")
		m.explainOversize(id, cwd, err)
	case ctx.Err() != nil:
		log.Printf("checkpoint: %s turn %d skipped: snapshot took over %s and was stopped", id, seq, captureTimeout)
		m.skip(id, seq, "the snapshot took too long and was stopped")
	default:
		log.Printf("checkpoint: capture %s turn %d: %v", id, seq, err)
		m.skip(id, seq, "the snapshot failed")
	}
}

// explainOversize logs, once per session, which directories made the capture too
// large, so the owner knows what to gitignore. The refusal stops counting at the
// cap and so names only the first offender in path order; this measures the
// whole thing (listing and stat only, bounded, background priority) to name the
// biggest, and runs off the turn path so the turn does not wait on it.
func (m *checkpointManager) explainOversize(id, cwd string, err error) {
	m.mu.Lock()
	if m.warned[id] {
		m.mu.Unlock()
		return
	}
	m.warned[id] = true
	m.mu.Unlock()
	go func() {
		top := m.survey(cwd, 5)
		if len(top) == 0 {
			log.Printf("checkpoint: %s: undo is off for this session: %v", id, err)
			return
		}
		names := make([]string, len(top))
		for i, d := range top {
			names[i] = d.String()
		}
		log.Printf("checkpoint: %s: undo is off for this session: %s has more than %d MB or %d files of new or changed content beyond HEAD; largest: %s (gitignore these to get undo back)",
			id, cwd, checkpoint.MaxCaptureBytes>>20, checkpoint.MaxCaptureFiles, strings.Join(names, ", "))
	}()
}

// skip records that a turn has no checkpoint, and why.
func (m *checkpointManager) skip(id string, seq uint64, reason string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.skipped[id] == nil {
		m.skipped[id] = map[uint64]string{}
	}
	m.skipped[id][seq] = reason
}

// missing is what undo says about a turn with no checkpoint: the reason it was
// skipped when that is known, else the plain fact.
func (m *checkpointManager) missing(id string, seq uint64) string {
	m.mu.Lock()
	reason := m.skipped[id][seq]
	m.mu.Unlock()
	if reason == "" {
		return "no checkpoint for that turn"
	}
	return "no checkpoint for that turn: " + reason
}

func (m *checkpointManager) record(id string, seq uint64, ref checkpoint.Ref) {
	m.mu.Lock()
	defer m.mu.Unlock()
	list := m.byID[id]
	for i, e := range list {
		if e.Seq == seq { // a re-prompt of the same turn replaces its checkpoint
			list[i].Ref = string(ref)
			list[i].CapturedAt = time.Now().Unix()
			return
		}
	}
	m.byID[id] = append(list, checkpointEntry{Seq: seq, Ref: string(ref), CapturedAt: time.Now().Unix()})
}

// list returns a session's turn checkpoints. cwd lets it fall back to the git
// shadow refs when the in-memory map is empty -- which is exactly the case after a
// restart, since the refs persist but the map does not. Git is the source of truth;
// the map is a warm cache for the live process.
func (m *checkpointManager) list(id, cwd string) []checkpointEntry {
	m.mu.Lock()
	cached := m.byID[id]
	if len(cached) > 0 {
		out := make([]checkpointEntry, len(cached))
		copy(out, cached)
		m.mu.Unlock()
		return out
	}
	m.mu.Unlock()

	if cwd == "" {
		return []checkpointEntry{}
	}
	snaps := checkpoint.List(cwd, id)
	out := make([]checkpointEntry, 0, len(snaps))
	for _, s := range snaps {
		out = append(out, checkpointEntry{Seq: s.Seq, Ref: string(s.Ref), CapturedAt: s.CapturedAt})
	}
	// Warm the cache so the client's follow-up calls (and a revert) hit memory.
	if len(out) > 0 {
		m.mu.Lock()
		if len(m.byID[id]) == 0 {
			m.byID[id] = append([]checkpointEntry(nil), out...)
		}
		m.mu.Unlock()
	}
	return out
}

func (m *checkpointManager) refForSeq(id, cwd string, seq uint64) (checkpoint.Ref, bool) {
	m.mu.Lock()
	for _, e := range m.byID[id] {
		if e.Seq == seq {
			m.mu.Unlock()
			return checkpoint.Ref(e.Ref), true
		}
	}
	m.mu.Unlock()
	// Not in the live cache -- reconstruct from git (post-restart) using cwd.
	for _, e := range m.list(id, cwd) {
		if e.Seq == seq {
			return checkpoint.Ref(e.Ref), true
		}
	}
	return "", false
}

// forget drops a session's checkpoint records (the shadow refs are left for git GC).
func (m *checkpointManager) forget(id string) {
	m.mu.Lock()
	delete(m.byID, id)
	delete(m.skipped, id)
	delete(m.warned, id)
	m.mu.Unlock()
}

// --- handlers ----------------------------------------------------------------

// handleListCheckpoints returns the turns that have a restorable pre-turn snapshot,
// so the client can show a revert affordance on those turns.
func (s *Server) handleListCheckpoints(w http.ResponseWriter, r *http.Request) {
	if s.checkpoints == nil {
		writeJSON(w, http.StatusOK, []checkpointEntry{})
		return
	}
	id := r.PathValue("id")
	// cwd, if the session is live, lets list() rebuild from git after a restart.
	var cwd string
	if sess, ok := s.mgr.Get(id); ok {
		cwd = sess.Cwd
	}
	writeJSON(w, http.StatusOK, s.checkpoints.list(id, cwd))
}

// handleRevert restores the working tree to a turn's pre-turn snapshot (undo the
// turn's file changes) or to a raw ref (used to undo a previous revert). It returns
// the safety ref it captured first, so the revert is itself undoable. It does NOT
// touch the conversation or un-do a commit the agent made -- only the working tree.
// handleRevertPreview reports exactly what a revert of this turn would change,
// so the client can ask the question with the answer in hand.
//
// It exists because a revert is a whole-repository operation, not a per-turn one:
// it also discards every later turn's edits, anything changed in an editor since,
// and any untracked file in the repo. The client could list the files the turn's
// own tool calls touched, and that list would be reassuringly short and wrong.
// Only git knows.
func (s *Server) handleRevertPreview(w http.ResponseWriter, r *http.Request) {
	id := r.PathValue("id")
	sess, ok := s.mgr.Get(id)
	if !ok {
		writeErr(w, http.StatusNotFound, "session not found")
		return
	}
	if s.checkpoints == nil {
		writeErr(w, http.StatusBadRequest, "checkpoints are not available")
		return
	}
	seq, _ := strconv.ParseUint(r.URL.Query().Get("seq"), 10, 64)
	ref, found := s.checkpoints.refForSeq(id, sess.Cwd, seq)
	if !found {
		writeErr(w, http.StatusBadRequest, s.checkpoints.missing(id, seq))
		return
	}
	changed, removed, err := checkpoint.Preview(sess.Cwd, ref)
	if err != nil {
		if err == checkpoint.ErrNoRef {
			writeErr(w, http.StatusGone, "that checkpoint no longer exists")
			return
		}
		writeErr(w, http.StatusBadRequest, err.Error())
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{
		"changed": changed,
		"removed": removed,
	})
}

func (s *Server) handleRevert(w http.ResponseWriter, r *http.Request) {
	id := r.PathValue("id")
	sess, ok := s.mgr.Get(id)
	if !ok {
		writeErr(w, http.StatusNotFound, "session not found")
		return
	}
	var body struct {
		Seq uint64 `json:"seq"`
		Ref string `json:"ref"` // undo-a-revert: restore directly to a safety ref
	}
	_ = json.NewDecoder(r.Body).Decode(&body)

	var ref checkpoint.Ref
	switch {
	case body.Ref != "":
		// Only a ref kunai minted for THIS session. Restore is a hard reset of the
		// whole repository, and this field exists solely so an undo can name the
		// safety ref the previous revert handed back; it is not a way to ask for an
		// arbitrary commit-ish. Anything git would resolve used to be accepted here,
		// including another session's checkpoint, a branch or "HEAD~50".
		ref = checkpoint.Ref(body.Ref)
		if !ref.OwnedBy(id) {
			writeErr(w, http.StatusBadRequest, "that is not a checkpoint of this session")
			return
		}
	case s.checkpoints != nil:
		if got, found := s.checkpoints.refForSeq(id, sess.Cwd, body.Seq); found {
			ref = got
		}
	}
	if ref == "" {
		msg := "no checkpoint for that turn"
		if s.checkpoints != nil {
			msg = s.checkpoints.missing(id, body.Seq)
		}
		writeErr(w, http.StatusBadRequest, msg)
		return
	}

	cwd := sess.Cwd
	// A nanosecond-tagged safety ref so concurrent reverts never collide.
	safety, err := checkpoint.Restore(cwd, ref, checkpoint.SafetyRefFor(id, uint64(time.Now().UnixNano())))
	if err != nil {
		if err == checkpoint.ErrNoRef {
			writeErr(w, http.StatusGone, "that checkpoint no longer exists")
			return
		}
		writeErr(w, http.StatusBadRequest, "revert failed: "+err.Error())
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{
		"reverted_to": string(ref),
		"safety_ref":  string(safety), // POST this back as {"ref": ...} to undo the revert
	})
}
