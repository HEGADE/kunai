package session

import "time"

// The conversation is also open somewhere else.
//
// Two `claude` processes resuming one conversation both append to its one
// transcript, and neither refuses (measured against CLI 2.1.345): each carries
// on from its own idea of the conversation, so they diverge in silence. kunai
// cannot stop the other process and must never kill something it did not
// start, so what it can do is stop ITSELF from adding to the divergence and say
// so. The server decides that another process holds the conversation
// (internal/dualwrite); the session only holds its own prompts and announces
// it.
//
// While held, nothing new reaches the CLI from kunai: a prompt typed now waits
// in the queue like one sent mid-turn, the queue does not drain, a loop does
// not take its next iteration, and Send now leaves a prompt where it is. A turn
// already running is allowed to finish, because cutting it off loses work and
// changes nothing about the divergence that has already happened. Dismiss
// releases the hold and everything waiting runs in order; continuing as a copy
// moves the waiting prompts to the fork (Manager.Fork).

// Elsewhere describes the other process, for the banner.
type Elsewhere struct {
	// Terminal is an interactive terminal `claude`; otherwise it is another
	// program driving the CLI (a `claude -p`, another kunai).
	Terminal bool `json:"terminal,omitempty"`
	PID      int  `json:"pid,omitempty"`
	// AgoMS is how long ago the other process was last active, measured on the
	// server when the event was sent, so a phone with a wrong clock still reads
	// it right (it adds only the time since it received it). 0 when unknown.
	AgoMS int64 `json:"ago_ms,omitempty"`
}

// ElsewhereCheck asks whether the conversation is open elsewhere right now. It
// returns nil when it is not. It runs at a turn boundary, on the event pump, so
// it must be quick (a directory read, not a network call).
type ElsewhereCheck func() (e *Elsewhere, activeAt time.Time)

// SetElsewhereCheck registers the boundary check. The server calls it once per
// session; nil disables the boundary check (the server's slow tick still runs).
func (s *Session) SetElsewhereCheck(fn ElsewhereCheck) {
	s.mu.Lock()
	s.elsewhereCheck = fn
	s.mu.Unlock()
}

// SetElsewhere holds the session's prompts because the conversation is open
// elsewhere, and tells every attached client. Repeating it with the same
// process only refreshes when it was last active.
func (s *Session) SetElsewhere(e Elsewhere, activeAt time.Time) {
	s.mu.Lock()
	if s.closed {
		s.mu.Unlock()
		return
	}
	same := s.elsewhere != nil && *s.elsewhere == Elsewhere{Terminal: e.Terminal, PID: e.PID}
	cp := Elsewhere{Terminal: e.Terminal, PID: e.PID}
	s.elsewhere = &cp
	s.elsewhereAt = activeAt
	if !same {
		s.emitLocked(s.elsewhereEventLocked())
	}
	s.mu.Unlock()
}

// DismissElsewhere releases the hold: the person has seen the warning and
// chosen to carry on here. Whatever waited runs now, in order.
func (s *Session) DismissElsewhere() {
	s.mu.Lock()
	if s.elsewhere == nil {
		s.mu.Unlock()
		return
	}
	s.elsewhere = nil
	s.elsewhereAt = time.Time{}
	s.emitLocked(AppEvent{T: EvElsewhere})
	s.mu.Unlock()
	s.drainQueue()
	s.advanceLoop()
}

// HeldElsewhere reports whether the session is holding its prompts.
func (s *Session) HeldElsewhere() bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.elsewhere != nil
}

// ElsewhereState is what the session is holding for, and when that process
// was last active; nil when it is not holding.
func (s *Session) ElsewhereState() (*Elsewhere, time.Time) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.elsewhere == nil {
		return nil, time.Time{}
	}
	e := *s.elsewhere
	return &e, s.elsewhereAt
}

// elsewhereEventLocked is the announcement, with the age measured now. It is
// sent live and never enters the replay ring (like the agent board): a
// replayed hold would carry an age measured minutes ago and, worse, re-announce
// a hold that has since been released, while hello already carries the state
// as it is at the moment of attaching.
func (s *Session) elsewhereEventLocked() AppEvent {
	return AppEvent{T: EvElsewhere, Elsewhere: s.elsewhereNowLocked()}
}

// elsewhereNowLocked is the current state with its age measured now, nil when
// nothing is held. Used by hello too, so a late attach sees the banner.
func (s *Session) elsewhereNowLocked() *Elsewhere {
	if s.elsewhere == nil {
		return nil
	}
	e := *s.elsewhere
	if !s.elsewhereAt.IsZero() {
		if ago := time.Since(s.elsewhereAt).Milliseconds(); ago > 0 {
			e.AgoMS = ago
		}
	}
	return &e
}

// heldAtBoundary is asked before kunai sends anything the person did not just
// type (a queued prompt, a loop iteration). It runs the boundary check, outside
// the lock, and reports whether to hold.
func (s *Session) heldAtBoundary() bool {
	s.mu.Lock()
	held := s.elsewhere != nil
	check := s.elsewhereCheck
	s.mu.Unlock()
	if held {
		return true
	}
	if check == nil {
		return false
	}
	e, at := check()
	if e == nil {
		return false
	}
	s.SetElsewhere(*e, at)
	return true
}

// ConfigDir is the Claude config dir this session's account keeps its
// transcripts and process registry in, "" for the default.
func (s *Session) ConfigDir() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.cliEnv["CLAUDE_CONFIG_DIR"]
}

// EntrypointIsCLI reports that this session's CLI would stamp its own
// transcript lines "cli", which is what a terminal writes, because its
// environment says so. Then a "cli" line proves nothing about who wrote it.
func (s *Session) EntrypointIsCLI() bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.cliEnv["CLAUDE_CODE_ENTRYPOINT"] == "cli"
}

// LastAssistantUUID is the id of the newest message this process's model
// wrote, "" before it has written one. A fork branches from it, so the copy
// continues THIS side of a conversation two processes have been writing.
func (s *Session) LastAssistantUUID() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.lastAssistantUUID
}
