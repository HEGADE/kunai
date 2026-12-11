package server

// A conversation open in kunai and in a terminal at the same time.
//
// Two `claude` processes on one conversation both append to its transcript and
// neither refuses, so the two diverge in silence (measured; see
// internal/dualwrite for the signals and why they were chosen). kunai cannot
// stop the other process and must never kill what it did not start, so it
// does the two things it can:
//
//   - Resuming one that is open elsewhere (the terminal came first): the
//     create call says so instead of starting, when the client asked it to
//     check, and the client offers a copy (--fork-session, which never writes
//     the original), "open anyway", or cancel. A client that does not ask is
//     never refused, so an older app behaves exactly as before.
//   - One kunai is driving that a terminal then opens (kunai came first): a
//     slow tick plus a check at every turn boundary notices, and the session
//     holds its prompts and shows a banner offering a copy or dismiss. A turn
//     already running finishes.
//
// Detection only ever warns. A false alarm that blocked work would be worse
// than the problem, so every signal used is one that measured clean.

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"log"
	"net/http"
	"os"
	"sync"
	"time"

	"github.com/hegade/kunai/internal/dualwrite"
	"github.com/hegade/kunai/internal/session"
)

const (
	// elsewhereTick is the slow sweep over live sessions. The turn-boundary
	// check is what guards a queued prompt; this only makes the banner appear
	// while a session sits idle.
	elsewhereTick = 15 * time.Second
	// foreignWindow is how recent a terminal's write must be to count.
	foreignWindow = 10 * time.Minute
	// handoffGrace covers the /kunai handoff, which opens the link before its
	// script has finished closing the terminal's `claude` (it waits for the
	// turn to render, then kills it). Within this window of a handoff the
	// terminal is on its way out by design and is not reported.
	handoffGrace = 2 * time.Minute
	// maxForeignRead bounds one tick's read of a transcript's new bytes.
	maxForeignRead = 8 << 20
)

// dualWatch is the server's per-session record for the case-2 watch. Zero
// value is ready to use.
type dualWatch struct {
	mu       sync.Mutex
	watch    map[string]*watchState
	handoffs map[string]time.Time
}

type watchState struct {
	path      string       // the transcript, once it exists
	offset    int64        // bytes already accounted for
	dismissed map[int]bool // processes the person has said to ignore
}

// noteHandoff records that a terminal is handing id over to kunai.
func (d *dualWatch) noteHandoff(id string) {
	d.mu.Lock()
	defer d.mu.Unlock()
	if d.handoffs == nil {
		d.handoffs = map[string]time.Time{}
	}
	now := time.Now()
	for k, at := range d.handoffs {
		if now.Sub(at) > handoffGrace {
			delete(d.handoffs, k)
		}
	}
	d.handoffs[id] = now
}

// handedOff reports a handoff of id within the grace window.
func (d *dualWatch) handedOff(id string) bool {
	d.mu.Lock()
	defer d.mu.Unlock()
	at, ok := d.handoffs[id]
	return ok && time.Since(at) < handoffGrace
}

// state returns id's record, creating it.
func (d *dualWatch) state(id string) *watchState {
	if d.watch == nil {
		d.watch = map[string]*watchState{}
	}
	st := d.watch[id]
	if st == nil {
		st = &watchState{dismissed: map[int]bool{}}
		d.watch[id] = st
	}
	return st
}

// liveHolders is every process other than kunai's own holding conversation id
// under configDir.
func (s *Server) liveHolders(configDir, id string) []dualwrite.Holder {
	return dualwrite.Holders(dualwrite.RegistryDir(configDir), id, s.mgr.OwnsPID)
}

// tickScan is one sweep's view of the registries, read once per account
// rather than once per session: on a Mac, telling a live process from a
// reused pid costs a `ps` each.
type tickScan map[string]map[string][]dualwrite.Holder

func (t tickScan) holders(s *Server, configDir, id string) []dualwrite.Holder {
	if t == nil {
		return s.liveHolders(configDir, id)
	}
	byID, ok := t[configDir]
	if !ok {
		byID = dualwrite.Scan(dualwrite.RegistryDir(configDir), s.mgr.OwnsPID)
		t[configDir] = byID
	}
	return byID[id]
}

// elsewhereOf turns holders into the announcement, preferring a terminal
// (the case worth naming) and the most recently active.
func elsewhereOf(hs []dualwrite.Holder) (*session.Elsewhere, time.Time) {
	if len(hs) == 0 {
		return nil, time.Time{}
	}
	best := hs[0]
	for _, h := range hs[1:] {
		if (h.Terminal && !best.Terminal) || (h.Terminal == best.Terminal && h.Since.After(best.Since)) {
			best = h
		}
	}
	return &session.Elsewhere{Terminal: best.Terminal, PID: best.PID}, best.Since
}

// openElsewhere answers case 1: is the conversation about to be resumed open
// in another process right now? A handoff in progress is not.
func (s *Server) openElsewhere(configDir, id string) (*session.Elsewhere, time.Time, []dualwrite.Holder) {
	if id == "" || s.dual.handedOff(id) {
		return nil, time.Time{}, nil
	}
	hs := s.liveHolders(configDir, id)
	e, at := elsewhereOf(hs)
	if e == nil {
		return nil, time.Time{}, nil
	}
	// The transcript's own mtime is the better "last active": the registry's
	// status time moves only when the terminal changes state.
	if p := transcriptPath(configDir, id); p != "" {
		if fi, err := os.Stat(p); err == nil && fi.ModTime().After(at) {
			at = fi.ModTime()
		}
	}
	return e, at, hs
}

// watchSession starts the case-2 watch on a session kunai is driving: the
// transcript as it stands now is kunai's starting point, and the turn-boundary
// check is installed. ignore lists processes the person already chose to
// ignore (an "open anyway" over a live terminal). Called from armSession, so a
// respawn re-arms it; what was dismissed survives that.
func (s *Server) watchSession(sess *session.Session, ignore []dualwrite.Holder) {
	path := transcriptPath(sess.ConfigDir(), sess.ID)
	var size int64
	if path != "" {
		if fi, err := os.Stat(path); err == nil {
			size = fi.Size()
		}
	}
	s.dual.mu.Lock()
	st := s.dual.state(sess.ID)
	st.path, st.offset = path, size
	for _, h := range ignore {
		st.dismissed[h.PID] = true
	}
	s.dual.mu.Unlock()
	sess.SetElsewhereCheck(func() (*session.Elsewhere, time.Time) { return s.checkElsewhere(sess) })
}

// checkElsewhere is the case-2 check for one live session.
func (s *Server) checkElsewhere(sess *session.Session) (*session.Elsewhere, time.Time) {
	return s.checkElsewhereWith(sess, nil)
}

// checkElsewhereWith is checkElsewhere reading the registry through scan
// (nil reads it fresh).
func (s *Server) checkElsewhereWith(sess *session.Session, scan tickScan) (*session.Elsewhere, time.Time) {
	dir := sess.ConfigDir()
	if s.dual.handedOff(sess.ID) {
		// A /kunai handoff: the terminal is still alive for a few seconds after
		// the link opens, and still writing the reply to the command that
		// handed it over. Both are expected, so what it writes now is taken as
		// read rather than counted later.
		s.dual.mu.Lock()
		st := s.dual.state(sess.ID)
		if st.path == "" {
			st.path = transcriptPath(dir, sess.ID)
		}
		if st.path != "" {
			if fi, err := os.Stat(st.path); err == nil {
				st.offset = fi.Size()
			}
		}
		s.dual.mu.Unlock()
		return nil, time.Time{}
	}
	hs := scan.holders(s, dir, sess.ID)

	s.dual.mu.Lock()
	st := s.dual.state(sess.ID)
	var fresh []dualwrite.Holder
	ignoredAlive := false
	for _, h := range hs {
		if st.dismissed[h.PID] {
			ignoredAlive = true
			continue
		}
		fresh = append(fresh, h)
	}
	if st.path == "" {
		// Found only now (a session whose transcript did not exist yet, or a
		// record a sweep pruned): what is already there is taken as read. Read
		// from zero, a terminal's lines from before kunai opened it would be
		// reported as written alongside it.
		if st.path = transcriptPath(dir, sess.ID); st.path != "" {
			if fi, err := os.Stat(st.path); err == nil {
				st.offset = fi.Size()
			}
		}
	}
	path, offset := st.path, st.offset
	s.dual.mu.Unlock()

	if e, at := elsewhereOf(fresh); e != nil {
		return e, at
	}
	if path == "" {
		return nil, time.Time{}
	}
	// No process admits to holding it; look for lines a terminal wrote since
	// kunai last looked. Skipped when kunai's own CLI would stamp "cli" too, and
	// when a process the person chose to ignore is still alive (its writes are
	// the ones they accepted).
	chunk, next := readFrom(path, offset)
	s.dual.mu.Lock()
	if cur := s.dual.state(sess.ID); cur.path == path {
		cur.offset = next
	}
	s.dual.mu.Unlock()
	if ignoredAlive || os.Getenv("CLAUDE_CODE_ENTRYPOINT") == "cli" || sess.EntrypointIsCLI() {
		return nil, time.Time{}
	}
	if n, last := dualwrite.ForeignWrites(chunk, time.Now().Add(-foreignWindow)); n > 0 {
		return &session.Elsewhere{Terminal: true}, last
	}
	return nil, time.Time{}
}

// readFrom reads a transcript's complete lines past offset and returns them
// with the offset to read from next time. A file that shrank was replaced (an
// account switch copies it afresh), so it starts over from its current end.
func readFrom(path string, offset int64) ([]byte, int64) {
	f, err := os.Open(path)
	if err != nil {
		return nil, offset
	}
	defer f.Close()
	fi, err := f.Stat()
	if err != nil {
		return nil, offset
	}
	size := fi.Size()
	if size < offset {
		return nil, size
	}
	if size == offset {
		return nil, offset
	}
	start := offset
	if size-start > maxForeignRead {
		start = size - maxForeignRead // only the newest bytes can be within the window anyway
	}
	buf := make([]byte, size-start)
	n, err := f.ReadAt(buf, start)
	if err != nil && !errors.Is(err, io.EOF) {
		return nil, offset
	}
	kept := dualwrite.CompleteLines(buf[:n])
	if start > offset {
		// Started mid-file: the first line is probably partial, and the rest
		// is what counts.
		if i := indexNL(kept); i >= 0 {
			kept = kept[i+1:]
		}
	}
	return kept, start + int64(len(dualwrite.CompleteLines(buf[:n])))
}

func indexNL(b []byte) int {
	for i, c := range b {
		if c == '\n' {
			return i
		}
	}
	return -1
}

// elsewhereLoop is the slow sweep: every live session not already holding is
// checked, so the banner appears without waiting for the next turn to end.
func (s *Server) elsewhereLoop(ctx context.Context) {
	t := time.NewTicker(elsewhereTick)
	defer t.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-t.C:
		}
		live := map[string]bool{}
		scan := tickScan{}
		for _, sess := range s.mgr.Live() {
			live[sess.ID] = true
			if held, at := sess.ElsewhereState(); held != nil {
				s.maybeRelease(sess, held, at, scan)
				continue
			}
			if e, at := s.checkElsewhereWith(sess, scan); e != nil {
				log.Printf("session %s: also open in another process (pid %d, terminal %v); holding its prompts", sess.ID, e.PID, e.Terminal)
				sess.SetElsewhere(*e, at)
			}
		}
		s.dual.mu.Lock()
		for id := range s.dual.watch {
			if !live[id] {
				delete(s.dual.watch, id)
			}
		}
		s.dual.mu.Unlock()
	}
}

// maybeRelease lets a held session go once the reason has: the other process
// has exited, or (for a hold raised by writes alone, with no process owning
// up) the terminal has been quiet for the whole window. Holding past that
// protects nothing, and it is what keeps an app too old to show the banner
// from being stuck behind it: its queued prompt simply runs once the terminal
// closes.
func (s *Server) maybeRelease(sess *session.Session, held *session.Elsewhere, at time.Time, scan tickScan) {
	hs := scan.holders(s, sess.ConfigDir(), sess.ID)
	s.dual.mu.Lock()
	st := s.dual.state(sess.ID)
	stillHeld := false
	for _, h := range hs {
		if !st.dismissed[h.PID] {
			stillHeld = true
			break
		}
	}
	s.dual.mu.Unlock()
	if stillHeld {
		return
	}
	if held.PID == 0 && time.Since(at) < foreignWindow {
		return
	}
	log.Printf("session %s: the other process has gone; releasing held prompts", sess.ID)
	sess.DismissElsewhere()
}

// handleDismissElsewhere is "Dismiss" on the banner: carry on here. The
// processes holding the conversation now are ignored from here on, and the
// transcript is taken as read, so the same warning does not come straight
// back; a NEW process opening it still warns.
func (s *Server) handleDismissElsewhere(w http.ResponseWriter, r *http.Request) {
	id := r.PathValue("id")
	sess, ok := s.mgr.Get(id)
	if !ok {
		writeErr(w, http.StatusNotFound, "session not live")
		return
	}
	hs := s.liveHolders(sess.ConfigDir(), id)
	s.dual.mu.Lock()
	st := s.dual.state(id)
	for _, h := range hs {
		st.dismissed[h.PID] = true
	}
	if st.path == "" {
		st.path = transcriptPath(sess.ConfigDir(), id)
	}
	if st.path != "" {
		if fi, err := os.Stat(st.path); err == nil {
			st.offset = fi.Size()
		}
	}
	s.dual.mu.Unlock()
	sess.DismissElsewhere()
	w.WriteHeader(http.StatusNoContent)
}

// handleForkSession is "Continue as a copy": the session is replaced by a fork
// of its conversation under a new id, branching from this process's own last
// message, and what was held moves with it. The original is left to whatever
// else has it open.
func (s *Server) handleForkSession(w http.ResponseWriter, r *http.Request) {
	id := r.PathValue("id")
	sess, ok := s.mgr.Get(id)
	if !ok {
		writeErr(w, http.StatusNotFound, "session not live")
		return
	}
	dir := sess.ConfigDir()
	from := sess.ClaudeSessionID()
	if from == "" {
		from = id
	}
	at := sess.LastAssistantUUID()
	if at == "" {
		// Not prompted in this process: kunai's side of the conversation is the
		// transcript as it was when kunai opened it.
		s.dual.mu.Lock()
		st := s.dual.state(id)
		path, offset := st.path, st.offset
		s.dual.mu.Unlock()
		at = lastAssistantBefore(path, offset)
	}
	// The CLI refuses to start on a message it cannot find; forking from the
	// newest message instead is the better failure.
	if at != "" && !dualwriteHas(dir, from, at) {
		at = ""
	}
	ctx, cancel := context.WithTimeout(r.Context(), 45*time.Second)
	defer cancel()
	fork, err := s.mgr.Fork(ctx, id, at, loadTranscriptTurns, s.armSession)
	if err != nil {
		status := http.StatusBadRequest
		if errors.Is(err, session.ErrForkBusy) || errors.Is(err, session.ErrForkLoop) {
			status = http.StatusConflict
		}
		writeErr(w, status, err.Error())
		return
	}
	s.forgetSession(id) // the original ended here, exactly as a close ends it
	log.Printf("session %s: continued as a copy, %s", id, fork.ID)
	writeJSON(w, http.StatusOK, fork.Meta())
}

// dualwriteHas reports that conversation id's transcript holds message uuid.
func dualwriteHas(configDir, id, uuid string) bool {
	return dualwrite.HasMessage(transcriptPath(configDir, id), uuid)
}

// lastAssistantBefore is the uuid of the last top-level assistant message in
// the first limit bytes of a transcript, "" when there is none.
func lastAssistantBefore(path string, limit int64) string {
	if path == "" || limit <= 0 {
		return ""
	}
	f, err := os.Open(path)
	if err != nil {
		return ""
	}
	defer f.Close()
	// Only the tail of that prefix matters; read the last few MB of it.
	start := limit - 4<<20
	if start < 0 {
		start = 0
	}
	buf := make([]byte, limit-start)
	n, err := f.ReadAt(buf, start)
	if err != nil && !errors.Is(err, io.EOF) {
		return ""
	}
	last := ""
	for _, line := range splitLines(buf[:n]) {
		var l struct {
			Type        string `json:"type"`
			UUID        string `json:"uuid"`
			IsSidechain bool   `json:"isSidechain"`
		}
		if json.Unmarshal(line, &l) == nil && l.Type == "assistant" && !l.IsSidechain && l.UUID != "" {
			last = l.UUID
		}
	}
	return last
}

func splitLines(b []byte) [][]byte {
	var out [][]byte
	for len(b) > 0 {
		i := indexNL(b)
		if i < 0 {
			out = append(out, b)
			break
		}
		out = append(out, b[:i])
		b = b[i+1:]
	}
	return out
}
