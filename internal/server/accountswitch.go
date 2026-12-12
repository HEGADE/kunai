package server

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/hegade/kunai/internal/session"
)

// Moving a live session to another account or provider, keeping its id and its
// conversation.
//
// A move is several steps -- read which account the session is on, copy its
// transcript into the target account's folder, close it, respawn it there -- and
// more than one thing asks for moves: a person picking an account, and
// auto-failover reacting to a usage wall (which can fire twice for one wall).
// These used to run side by side. Two moves of one session then staged the same
// transcript through the same temp file, each deleting the other's half-written
// copy, so one or both failed with "stat <transcript>.jsonl.tmp: no such file or
// directory" and the session stayed on the account it was walled on. Or one
// carried on from a stale reading: a failover that had checked "still on the
// walled account?" before a person switched by hand went on to move the session
// anyway, overriding the pick, and a switch that captured the session before
// another move copied the transcript from the account the session had already
// left, dropping the turns taken since. Seen in the service log as two switches
// of one session in the same second, and reproduced on demand with two
// simultaneous switches of a session with a long transcript.
//
// So every move of a session is serialised (moveSession), and whatever decided
// to move is asked again under that lock, against the session as it stands now.

// errStoodDown is a move whose caller withdrew it once it saw the session as it
// is now (failover finding the session already moved by hand).
var errStoodDown = errors.New("the session changed while the move waited")

// handleSetAccount switches a live session to a different account, keeping its
// conversation. Claude ties a conversation's memory to the account's config dir,
// so the transcript is copied into the target account's projects folder first,
// then the session is respawned under that account with --resume. The resumed
// process authenticates and bills as the new account; its first turn re-reads the
// whole context uncached (the accepted cost of the switch). The id is unchanged.
func (s *Server) handleSetAccount(w http.ResponseWriter, r *http.Request) {
	id := r.PathValue("id")
	sess, ok := s.mgr.Get(id)
	if !ok {
		writeErr(w, http.StatusNotFound, "session not found")
		return
	}
	var req struct {
		Name string `json:"name"`
		// Model is what to run once there, for a client whose model menu lists
		// every provider's models: picking one in another provider's group is a
		// move AND a model, and as two requests the second raced the first
		// respawn's hello and lost. A provider model is pinned onto the provider
		// (as /provider-model does); a Claude tier becomes the spawn model.
		Model string `json:"model"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		writeErr(w, http.StatusBadRequest, "invalid body")
		return
	}
	req.Model = strings.TrimSpace(req.Model)
	if p := s.providerNamed(req.Name); p != nil && req.Model != "" && !strings.EqualFold(p.Name, sess.Meta().CLI) {
		s.pinProviderModel(p, req.Model)
	}
	// Resolved strictly: the name IS the request here, so an unknown one has to
	// say so. resolveCLI would hand back the default account, which then compares
	// equal to a session already on the default and answers "already on it":
	// success, with nothing done. See lookupCLI.
	target, known := s.lookupCLI(req.Name)
	if !known {
		writeErr(w, http.StatusNotFound,
			"There is no account or provider called "+req.Name+" on this machine any more. Reload and pick again.")
		return
	}
	who := requester(r)
	if strings.EqualFold(target.Name, sess.Meta().CLI) {
		// Already on it. Asking for it while a move waits is how a person
		// takes the move back.
		if s.withdrawMove(sess) {
			log.Printf("account switch: session %s, %s asked to stay on %q", id, who, target.Name)
		}
		writeJSON(w, http.StatusOK, sess.Meta())
		return
	}
	log.Printf("account switch: session %s from %q to %q, asked by %s", id, sess.Meta().CLI, target.Name, who)
	// Pre-flight: confirm the target account is actually signed in before touching
	// the live session. The restart below closes the running process first, so a
	// switch to a signed-out account would drop the session (the conversation
	// survives on disk, but the live tab would not) and only fail afterwards, since
	// the respawn is async. Checking here refuses cleanly and leaves the current
	// session running untouched. This shells `auth status` once (~1s), the price of
	// a deliberate switch, not a per-turn cost.
	// A proxy provider has no OAuth login in a config dir -- the token in its env
	// is the whole auth -- so the sign-in preflight does not apply to it.
	if !isProxyProfile(target) && !authOK(target.Bin, target.configDir()) {
		writeErr(w, http.StatusConflict, "The "+target.Name+" account is signed out. Choose Sign in again next to it in Settings → Accounts, then retry.")
		return
	}
	// A provider's login is checked the same way, through the native proxy's own
	// token code; see providerpreflight.go.
	if why := s.providerLoginRefusal(r.Context(), target.Name); why != "" {
		writeErr(w, http.StatusConflict, why)
		return
	}
	spawn := ""
	if !isProxyProfile(target) && isClaudeTierModel(req.Model) {
		spawn = req.Model
	}
	// Mid-turn, the move waits for the turn: moving now would kill it. The
	// answer is 202 and the session's own pending_cli says where it is going.
	if s.deferMove(sess, pendingMove{target: target, spawn: spawn, asked: who}) {
		writeJSON(w, http.StatusAccepted, sess.Meta())
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 45*time.Second)
	defer cancel()
	// A person's pick is never withdrawn: whatever moved the session meanwhile,
	// this is where they asked for it to be.
	restarted, err := s.moveSession(ctx, id, target, spawn, nil)
	if errors.Is(err, errSessionGone) {
		writeErr(w, http.StatusNotFound, "session not found")
		return
	}
	if err != nil {
		writeErr(w, http.StatusBadRequest, err.Error())
		return
	}
	writeJSON(w, http.StatusOK, restarted.Meta())
}

// errSessionGone is a move of a session that ended while the move waited.
var errSessionGone = errors.New("session not found")

// moveSession moves session id onto target, keeping its id and conversation: the
// transcript is copied into target's config dir so the resumed process loads the
// full context under the new login, then the session is respawned there.
// spawnModel is the Claude model to spawn under; "" keeps the usual rule (carry
// the model over, or reset a provider model to the default tier).
//
// One move per session at a time, and the session is read from the manager
// INSIDE that lock rather than taken from the caller, so a move that waited
// behind another sees where the first one left it. still, when set, is asked
// about that session before anything is touched and withdraws the move by
// returning an error (failover uses it to stand down for a person's pick). A
// session already on target is answered as it is: there is nothing to move.
//
// Callers are responsible for any sign-in/provider-readiness preflight.
func (s *Server) moveSession(ctx context.Context, id string, target CLIProfile, spawnModel string, still func(cur *session.Session) error) (*session.Session, error) {
	unlock := s.moves.Lock(id)
	defer unlock()
	sess, ok := s.mgr.Get(id)
	if !ok {
		return nil, errSessionGone
	}
	if still != nil {
		if err := still(sess); err != nil {
			return nil, err
		}
	}
	if strings.EqualFold(target.Name, sess.Meta().CLI) {
		return sess, nil
	}
	// cid is the CLI-assigned id once a turn has happened; before that the
	// transcript (if any) lives under the handle id.
	cid := sess.ClaudeSessionID()
	if cid == "" {
		cid = id
	}
	cur := s.resolveCLI(sess.Meta().CLI)
	if _, err := stageTranscriptForSwitch(cur.configDir(), target.configDir(), cid, func() string {
		return s.transcriptForID(cid)
	}); err != nil {
		return nil, fmt.Errorf("could not move the conversation to that account: %w", err)
	}
	// Reset the model when the target account can't use the current one (a provider
	// model carried into a Claude account), so the picker shows a real tier and the
	// CLI spawns with a slot it understands.
	model := s.switchModelFor(target, sess.Meta().Model)
	if spawnModel != "" {
		model = spawnModel
	}
	target = s.prepareCodexProfile(ctx, target)
	restarted, err := s.mgr.RestartWithAccountModel(ctx, id, target.Name, target.Bin, target.effectiveEnv(), model, loadTranscriptTurns)
	if err != nil {
		return nil, err
	}
	s.armSession(restarted)
	return restarted, nil
}

// stageTranscriptForSwitch puts cid's transcript in the target account's projects
// folder so the resumed process loads the whole conversation under the new login.
//
// The source MUST come from the account the session is running on now (curDir).
// Resolving it with a cross-account scan instead was a data-loss bug: that scan
// walks the default account first, so switching away from a non-default account
// picked the default's own stale (or empty) copy as the "source" and wrote it
// over the target, and when the two resolved to the same path the copy truncated
// the real transcript to nothing. srcFallback is the cross-account lookup, used
// only when the current account has no copy (an id assigned but not yet flushed
// there). Returns the destination written, or "" when there was nothing to copy.
func stageTranscriptForSwitch(curDir, targetDir, cid string, srcFallback func() string) (string, error) {
	src := transcriptPath(curDir, cid)
	if src == "" && srcFallback != nil {
		src = srcFallback()
	}
	if src == "" {
		return "", nil
	}
	// The project-slug folder is derived from the cwd, so mirroring the source's
	// folder name puts the copy where the target's CLI will look for it.
	dst := filepath.Join(claudeRoot(targetDir), filepath.Base(filepath.Dir(src)), cid+".jsonl")
	if err := copyFile(src, dst); err != nil {
		return "", err
	}
	return dst, nil
}

// copyFile copies src to dst, creating dst's parent folder. Used to move a
// session's transcript into another account's config dir on an account switch.
func copyFile(src, dst string) error {
	in, err := os.Open(src)
	if err != nil {
		return err
	}
	defer in.Close()
	// Never copy a file onto itself: os.Create truncates the destination first, so
	// a self-copy would zero the source before reading it and destroy the
	// transcript. When src and dst are the same file the content is already in
	// place, so there is nothing to do. (This was a real data-loss bug: a switch
	// whose source lookup resolved to the target account's own copy wiped it.)
	si, siErr := in.Stat()
	if siErr == nil {
		if di, err := os.Stat(dst); err == nil && os.SameFile(si, di) {
			return nil
		}
	}
	if err := os.MkdirAll(filepath.Dir(dst), 0o700); err != nil {
		return err
	}
	// Stage into a temp file and rename it in, so an interrupted copy of a large
	// transcript never leaves a truncated file the resume would load as empty.
	//
	// The temp name is this copy's own. It used to be dst+".tmp", shared by every
	// copy to dst, and a copy began by deleting any file of that name as a
	// leftover: so two copies to one destination deleted each other's work and
	// failed with "stat ...jsonl.tmp: no such file or directory", or published a
	// file the other was still writing ("staged transcript is short").
	tmp := dst + "." + randomSuffix() + ".tmp"

	// Prefer a copy-on-write clone: where the filesystem supports it (btrfs, XFS
	// with reflink, and APFS on every modern Mac) an 80MB transcript is staged
	// instantly and costs no extra disk until one side diverges, and the clone is
	// a separate inode so the two accounts stay independent exactly as a byte copy
	// would leave them. ext4 refuses, and then we copy in 1MB chunks rather than
	// io.Copy's 32KB default: same bytes, ~30x fewer syscalls.
	if err := cloneFile(src, tmp); err != nil {
		out, err := os.OpenFile(tmp, os.O_RDWR|os.O_CREATE|os.O_EXCL, 0o600)
		if err != nil {
			return err
		}
		if _, err := io.CopyBuffer(out, in, make([]byte, 1<<20)); err != nil {
			out.Close()
			os.Remove(tmp)
			return err
		}
		if err := out.Close(); err != nil {
			os.Remove(tmp)
			return err
		}
	}
	// Whichever path ran, refuse to publish a short file. The failure that cost a
	// real conversation was a transcript arriving truncated, so the staged copy
	// must be at least as long as the source was when we opened it (a live
	// transcript may have grown meanwhile, which is fine; shrinking never is).
	fi, err := os.Stat(tmp)
	if err != nil {
		os.Remove(tmp)
		return err
	}
	if siErr == nil && fi.Size() < si.Size() {
		os.Remove(tmp)
		return fmt.Errorf("staged transcript is short: got %d bytes, source had %d", fi.Size(), si.Size())
	}
	if err := os.Rename(tmp, dst); err != nil {
		os.Remove(tmp)
		return err
	}
	return nil
}

// randomSuffix is a short random name part for a temp file nobody else will pick.
func randomSuffix() string {
	var b [6]byte
	_, _ = rand.Read(b[:])
	return hex.EncodeToString(b[:])
}
