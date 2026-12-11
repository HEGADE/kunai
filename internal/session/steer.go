package session

import (
	"encoding/json"
	"errors"

	"github.com/hegade/kunai/internal/claude"
)

// Steering: handing a queued prompt to the turn that is running now, instead of
// waiting for it to end.
//
// The CLI already knows how to do this, and measured against 2.1.345 it is the
// DEFAULT for a user message written to stdin mid-turn: the message is held
// until the next tool boundary and folded into the running turn as "The user
// sent a new message while you were working", alongside that tool's result. The
// agent reads it one step later, in the same turn. kunai never used it because
// it never writes mid-turn: a prompt sent while a turn runs waits in the
// session's own queue (see prompt). Steering is that queue entry going to the
// CLI early, on request.
//
// The one hard case is a steer that arrives after the last tool boundary. The
// turn then ends WITHOUT reading it, and the CLI starts a turn of its own for it
// a moment later. Nothing in a result frame says so; only the uuid the steer was
// stamped with does, through the command_lifecycle frames: "started" before the
// result means the running turn read it, "started" after the result means a new
// turn took it. So a result that lands while a steer is still unread does NOT end
// the turn here (steerTurnOver), and that steer's "started" opens the next turn
// exactly as if kunai had sent it, which is also what makes its message appear
// as the user turn it became rather than inside the turn that missed it.

// ErrCannotSteer is returned when the CLI cannot report what became of a steer.
// Without the lifecycle frames a steer that missed the turn would start a turn
// kunai cannot see, and the session would sit idle while the CLI works.
var ErrCannotSteer = errors.New("this Claude Code version cannot take a message mid-turn; it will run when the turn ends")

// capLifecycle is the system/init capability that promises command_lifecycle.
const capLifecycle = "msg_lifecycle_v1"

// noteCapabilities records what the CLI said it supports on system/init.
func (s *Session) noteCapabilities(raw json.RawMessage) {
	var init struct {
		Capabilities []string `json:"capabilities"`
	}
	if json.Unmarshal(raw, &init) != nil {
		return
	}
	ok := false
	for _, c := range init.Capabilities {
		if c == capLifecycle {
			ok = true
			break
		}
	}
	s.mu.Lock()
	s.canSteer = ok
	s.mu.Unlock()
}

// SendNow hands a queued prompt to the running turn, which reads it at its next
// step. With no turn running there is nothing to steer and the queue is about
// to run it anyway, so it is left where it is.
func (s *Session) SendNow(id string) error {
	return s.sendNow(id, FromOwner, false)
}

// PromptNow is Prompt, except that a turn already running reads it at its next
// step instead of after it ends. It is queued first and then sent on, so it
// shows exactly like a queued prompt hurried with Send now, and a CLI that
// cannot take it leaves it queued rather than losing it.
func (s *Session) PromptNow(text string, content any, atts []Attachment) error {
	q := &queuedPrompt{Text: text, Attachments: atts, content: content}
	if err := s.prompt(q); err != nil {
		return err
	}
	s.mu.Lock()
	id := q.ID // set only if it queued
	s.mu.Unlock()
	if id == "" {
		return nil
	}
	return s.SendNow(id)
}

// SendNowFrom is SendNow for whoever queued the prompt: a guest may hurry their
// own message, never the owner's (the ids are on everyone's stream).
func (s *Session) SendNowFrom(id string, from Origin) error {
	return s.sendNow(id, from, from != FromOwner)
}

func (s *Session) sendNow(id string, from Origin, checkOwner bool) error {
	s.mu.Lock()
	var q *queuedPrompt
	for _, it := range s.queue {
		if it.ID == id {
			q = it
			break
		}
	}
	if q == nil || q.steerID != "" {
		s.mu.Unlock()
		return nil // already ran, already cancelled, or already on its way
	}
	if checkOwner && q.from != from {
		s.mu.Unlock()
		return ErrNotYours
	}
	if s.state != StateRunning && s.state != StateAwaiting {
		s.mu.Unlock()
		return nil
	}
	if s.elsewhere != nil {
		// Held because the conversation is open elsewhere: the prompt stays
		// queued with the banner saying why, rather than slipping into the turn.
		s.mu.Unlock()
		return nil
	}
	if !s.canSteer {
		s.mu.Unlock()
		return ErrCannotSteer
	}
	// Marked under the lock, before the write, so a result racing this send
	// already sees a steer outstanding and keeps the turn open for it.
	q.steerID = newUUID()
	s.emitLocked(s.sequenceLocked(AppEvent{T: EvQueued, QueueID: q.ID, Text: q.display(), Attachments: q.Attachments, From: string(q.from), Steer: true}))
	steerID := q.steerID
	content := q.content
	if content == nil {
		content = q.Text
	}
	s.mu.Unlock()

	if err := s.drv.SendUserSteer(content, steerID); err != nil {
		// Never reached the CLI: back to an ordinary queued prompt.
		s.mu.Lock()
		if q.steerID == steerID {
			q.steerID = ""
			s.emitLocked(s.sequenceLocked(AppEvent{T: EvQueued, QueueID: q.ID, Text: q.display(), Attachments: q.Attachments, From: string(q.from)}))
		}
		s.mu.Unlock()
		return err
	}
	return nil
}

// steerOutstandingLocked reports whether a steer has gone to the CLI and has
// not been taken by a turn yet.
func (s *Session) steerOutstandingLocked() bool {
	for _, q := range s.queue {
		if q.steerID != "" {
			return true
		}
	}
	return false
}

// turnCarriesOver is asked when a result arrives. True means a steer is still
// unread, so the CLI is about to start a turn for it and this result is not
// the end of the session's work.
func (s *Session) turnCarriesOver() bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.steerOutstandingLocked() {
		s.steerTurnOver = true
		return true
	}
	return false
}

// onCommand follows a steer through the CLI's command_lifecycle frames.
func (s *Session) onCommand(cl *claude.CommandLifecycle) {
	s.mu.Lock()
	idx := -1
	for i, q := range s.queue {
		if q.steerID != "" && q.steerID == cl.CommandUUID {
			idx = i
			break
		}
	}
	if idx < 0 || cl.State == "queued" {
		s.mu.Unlock()
		return
	}
	q := s.queue[idx]
	s.queue = append(s.queue[:idx:idx], s.queue[idx+1:]...)
	s.emitLocked(s.sequenceLocked(AppEvent{T: EvUnqueued, QueueID: q.ID}))

	if cl.State != "started" {
		// Cancelled (or finished without ever starting). If a result was being
		// held open for it and nothing else is outstanding, the CLI will not
		// start another turn, so the turn ends here.
		finish := s.steerTurnOver && !s.steerOutstandingLocked()
		if finish {
			s.steerTurnOver = false
		}
		s.mu.Unlock()
		if finish {
			s.setState(StateIdle)
			s.drainQueue()
		}
		return
	}

	if s.steerTurnOver {
		// The running turn ended before it read this, so the CLI started a
		// turn for it: open that turn exactly as a sent prompt would.
		s.steerTurnOver = false
		userSeq := s.startTurnLocked(q)
		s.mu.Unlock()
		s.runCheckpointHook(userSeq)
		return
	}
	// Read mid-turn: the message lands in the conversation where the agent
	// picked it up, inside the turn that is still running.
	if !q.silent {
		s.emitLocked(s.sequenceLocked(AppEvent{T: EvUser, Text: q.Text, Attachments: q.Attachments, From: string(q.from), Steer: true}))
	}
	s.mu.Unlock()
}
