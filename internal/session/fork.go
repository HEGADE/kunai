package session

import (
	"context"
	"errors"
	"fmt"
)

// ErrForkBusy refuses a fork while a turn runs. The copy is taken from the
// transcript as it stands, so a fork made mid-turn would leave the rest of that
// turn behind in the original, and closing the session to make it would cut
// the turn off.
var ErrForkBusy = errors.New("let the running turn finish, then continue as a copy")

// ErrForkLoop refuses a fork while a loop runs: the loop's record belongs to
// this session's id, and moving a run nobody is watching onto a new id is not
// something to do as a side effect.
var ErrForkLoop = errors.New("stop the loop first, then continue as a copy")

// Fork replaces a live session with a copy of its conversation under a new id,
// so kunai stops writing a transcript that another process is also writing.
// The original conversation is left to that process, untouched from here on.
//
// at is the message the copy branches from ("" for the newest in the file);
// the caller passes this session's own last message, because once two
// processes have written one file its newest message may be the other one's.
// arm is called on the new session before anything is sent through it, so the
// prompts that were held here run with the server's hooks in place. They move
// across in order, with their attachments, and the old session is closed.
func (m *Manager) Fork(ctx context.Context, id, at string, seedFn func(configDir, cid string) []SeedTurn, arm func(*Session)) (*Session, error) {
	unlock := m.respawning.Lock(id)
	defer unlock()
	old, ok := m.Get(id)
	if !ok {
		return nil, fmt.Errorf("session %s not live", id)
	}
	if old.Busy() {
		return nil, ErrForkBusy
	}
	if old.InLoop() {
		return nil, ErrForkLoop
	}
	spec := specOf(old)
	meta := old.Meta()

	from := old.ClaudeSessionID()
	if from == "" && spec.forkFrom != "" {
		// A copy forked again before it ever ran: copy what it was copied from.
		from = spec.forkFrom
		if at == "" {
			at = spec.forkAt
		}
	}
	if from == "" {
		from = id // resumed and not yet prompted: the transcript is under the handle id
	}

	opts := CreateOptions{Cwd: meta.Cwd, Title: meta.Title}
	spec.apply(&opts)
	opts.ForkFrom, opts.ForkAt = from, at
	opts.Seed = seedFn(spec.configDir(), from)

	queued := old.takeQueue()
	sess, err := m.Create(ctx, opts)
	if err != nil {
		old.restoreQueue(queued)
		return nil, err
	}
	old.Close()
	if arm != nil {
		arm(sess)
	}
	for _, q := range queued {
		_ = sess.prompt(q)
	}
	return sess, nil
}

// takeQueue removes every prompt that has not reached the CLI and returns
// them, telling clients they have left this session. A steer is the CLI's
// already and stays.
func (s *Session) takeQueue() []*queuedPrompt {
	s.mu.Lock()
	defer s.mu.Unlock()
	var out, keep []*queuedPrompt
	for _, q := range s.queue {
		if q.steerID != "" {
			keep = append(keep, q)
			continue
		}
		out = append(out, q)
		s.emitLocked(s.sequenceLocked(AppEvent{T: EvUnqueued, QueueID: q.ID}))
	}
	s.queue = keep
	for _, q := range out {
		q.ID = "" // a new id is issued where it lands
	}
	return out
}

// restoreQueue puts back what takeQueue removed, when the fork failed.
func (s *Session) restoreQueue(qs []*queuedPrompt) {
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, q := range qs {
		q.ID = newQueueID()
		s.queue = append(s.queue, q)
		s.emitLocked(s.sequenceLocked(AppEvent{T: EvQueued, QueueID: q.ID, Text: q.display(), Attachments: q.Attachments, From: string(q.from)}))
	}
}
