package server

// A move to another account asked for while a turn runs waits for the turn.
//
// A move respawns the session's `claude` process, and the process IS the turn:
// moving mid-turn killed whatever the agent was in the middle of, a command
// half run or a file half written, and the reply with it. It read as kunai
// "stopping everything and behaving weirdly", because nothing said the switch
// was what ended the work. So a switch that arrives mid-turn is held here and
// run from the turn-end hook once the session has nothing in flight; the
// session announces where it is about to go (session/pending_move.go), and
// asking for the account it is already on withdraws the wait.
//
// "Nothing in flight" rather than "this turn ended": a queued prompt or a
// loop's next iteration starts the moment a turn ends, and moving then would
// cut THAT one off instead. The move waits for the session to be idle.

import (
	"context"
	"log"
	"net"
	"net/http"
	"strings"
	"sync"
	"time"

	"github.com/hegade/kunai/internal/session"
)

type pendingMove struct {
	sess   *session.Session // the incarnation asked about; a respawn makes it stale
	target CLIProfile
	spawn  string
	asked  string // who asked, for the log
}

type pendingMoves struct {
	mu sync.Mutex
	m  map[string]pendingMove
}

func (p *pendingMoves) put(id string, mv pendingMove) {
	p.mu.Lock()
	defer p.mu.Unlock()
	if p.m == nil {
		p.m = map[string]pendingMove{}
	}
	p.m[id] = mv
}

// take removes and returns the move waiting for this incarnation of a session.
func (p *pendingMoves) take(sess *session.Session) (pendingMove, bool) {
	p.mu.Lock()
	defer p.mu.Unlock()
	mv, ok := p.m[sess.ID]
	if !ok {
		return pendingMove{}, false
	}
	delete(p.m, sess.ID)
	if mv.sess != sess {
		return pendingMove{}, false // asked of a session that has since been respawned
	}
	return mv, true
}

// deferMove holds a move until the session is idle, and reports whether it
// did. False means the session is idle now and the caller should move at once.
func (s *Server) deferMove(sess *session.Session, mv pendingMove) bool {
	if !sess.Busy() {
		return false
	}
	mv.sess = sess
	s.pending.put(sess.ID, mv)
	sess.SetPendingAccount(mv.target.Name)
	// The turn may have ended between the check and the put, in which case its
	// hook has already looked and found nothing. Look again: if it is idle now
	// and the move is still ours to take, it is the caller's to run.
	if !sess.Busy() {
		if _, ok := s.pending.take(sess); ok {
			sess.SetPendingAccount("")
			return false
		}
	}
	log.Printf("account switch: session %s waits for its turn to end before moving to %q", sess.ID, mv.target.Name)
	return true
}

// withdrawMove drops a waiting move, reporting whether there was one.
func (s *Server) withdrawMove(sess *session.Session) bool {
	if _, ok := s.pending.take(sess); !ok {
		return false
	}
	sess.SetPendingAccount("")
	log.Printf("account switch: session %s stays on %q; the waiting move was withdrawn", sess.ID, sess.Meta().CLI)
	return true
}

// runPendingMove runs a waiting move once the session is idle, from the
// turn-end hook. It reports whether the session moved, so the hook can skip
// failover: a person's pick wins over it.
func (s *Server) runPendingMove(sess *session.Session) bool {
	if sess.Busy() {
		return false // a queued prompt or the next loop iteration took over; wait for that one
	}
	mv, ok := s.pending.take(sess)
	if !ok {
		return false
	}
	fail := func(why string) bool {
		sess.SetPendingAccount("")
		sess.ReportError("Could not move to " + mv.target.Name + ": " + why)
		log.Printf("account switch: session %s could not move to %q after its turn: %s", sess.ID, mv.target.Name, why)
		return false
	}
	// The login was checked when the switch was asked for, but a turn can run
	// for an hour; ask again rather than respawn onto an account that has
	// signed out since.
	if !isProxyProfile(mv.target) && !authOK(mv.target.Bin, mv.target.configDir()) {
		return fail("that account is signed out. Sign in again in Settings, Accounts.")
	}
	ctx, cancel := context.WithTimeout(s.lifetimeCtx(), 45*time.Second)
	defer cancel()
	if why := s.providerLoginRefusal(ctx, mv.target.Name); why != "" {
		return fail(why)
	}
	if _, err := s.moveSession(ctx, sess.ID, mv.target, mv.spawn, nil); err != nil {
		return fail(err.Error())
	}
	log.Printf("account switch: session %s moved to %q after its turn ended (asked by %s)", sess.ID, mv.target.Name, mv.asked)
	return true
}

func (s *Server) lifetimeCtx() context.Context {
	if s.baseCtx != nil {
		return s.baseCtx
	}
	return context.Background()
}

// requester names who sent a request, for the log: which app, from where. An
// account switch nobody remembers asking for is otherwise impossible to trace.
func requester(r *http.Request) string {
	ua := r.UserAgent()
	app := ua
	switch {
	case strings.HasPrefix(ua, "kunai-desktop"):
		app = "the desktop app"
	case strings.HasPrefix(ua, "ureq/"):
		app = "the desktop app (older build)"
	case strings.Contains(ua, "Mozilla/"):
		app = "a browser"
	case ua == "":
		app = "an unnamed client"
	}
	if len(app) > 60 {
		app = app[:60]
	}
	host, _, err := net.SplitHostPort(r.RemoteAddr)
	if err != nil {
		host = r.RemoteAddr
	}
	return app + " at " + host
}
