package session

import (
	"encoding/json"
	"testing"
	"time"

	"github.com/hegade/kunai/internal/claude"
)

// waitFor reads events until one satisfies ok, and returns everything read.
func waitFor(t *testing.T, sub *Subscriber, what string, ok func(AppEvent) bool) []AppEvent {
	t.Helper()
	var seen []AppEvent
	deadline := time.After(2 * time.Second)
	for {
		select {
		case ev := <-sub.ch:
			seen = append(seen, ev)
			if ok(ev) {
				return seen
			}
		case <-deadline:
			t.Fatalf("timed out waiting for %s; saw %+v", what, seen)
		}
	}
}

func steerable(t *testing.T) (*fakeDriver, *Session, *Subscriber) {
	t.Helper()
	f := newFakeDriver()
	s := newSession("s1", "/tmp/p", "", f)
	_, _, sub := s.Attach(0)
	f.events <- claude.Event{Kind: claude.EventInit, Raw: json.RawMessage(`{"capabilities":["interrupt_cancel_queued_v1","msg_lifecycle_v1"]}`)}
	deadline := time.Now().Add(2 * time.Second)
	for {
		s.mu.Lock()
		ok := s.canSteer
		s.mu.Unlock()
		if ok {
			break
		}
		if time.Now().After(deadline) {
			t.Fatal("capabilities never recorded")
		}
		time.Sleep(5 * time.Millisecond)
	}
	if err := s.Prompt("long task", nil, nil); err != nil {
		t.Fatal(err)
	}
	if err := s.Prompt("also do this", nil, nil); err != nil {
		t.Fatal(err)
	}
	return f, s, sub
}

func queuedID(t *testing.T, sub *Subscriber) string {
	t.Helper()
	got := waitFor(t, sub, "queued", func(e AppEvent) bool { return e.T == EvQueued })
	return got[len(got)-1].QueueID
}

func lifecycle(uuid, state string) claude.Event {
	return claude.Event{Kind: claude.EventCommand, Command: &claude.CommandLifecycle{CommandUUID: uuid, State: state}}
}

// Send now writes the queued prompt into the running turn, and when the turn
// reads it the message appears inside that turn, which then ends normally.
func TestSendNowFoldsIntoRunningTurn(t *testing.T) {
	f, s, sub := steerable(t)
	defer s.Close()
	id := queuedID(t, sub)

	if err := s.SendNow(id); err != nil {
		t.Fatal(err)
	}
	if got := waitPrompts(t, f, 2); got[1] != "also do this" {
		t.Fatalf("driver got %v", got)
	}
	ev := waitFor(t, sub, "steer announcement", func(e AppEvent) bool { return e.T == EvQueued })
	if last := ev[len(ev)-1]; !last.Steer || last.QueueID != id {
		t.Fatalf("want the queued prompt re-announced as a steer, got %+v", last)
	}
	// Sending now twice must not write it twice.
	_ = s.SendNow(id)
	// Nor may a cancel pull it back once the CLI holds it.
	s.CancelQueued(id)

	uuid := f.steers[0]
	f.events <- lifecycle(uuid, "queued")
	f.events <- lifecycle(uuid, "started")
	got := waitFor(t, sub, "steered user message", func(e AppEvent) bool { return e.T == EvUser })
	user := got[len(got)-1]
	if !user.Steer || user.Text != "also do this" {
		t.Fatalf("want the steer shown as a user message in the turn, got %+v", user)
	}
	sawUnqueued := false
	for _, e := range got {
		if e.T == EvUnqueued && e.QueueID == id {
			sawUnqueued = true
		}
		if e.T == EvState && e.State == StateRunning {
			t.Fatalf("a steer read mid-turn must not start a turn: %+v", got)
		}
	}
	if !sawUnqueued {
		t.Fatalf("the queue entry must be withdrawn, got %+v", got)
	}

	f.events <- claude.Event{Kind: claude.EventResult, Raw: json.RawMessage(`{"subtype":"success"}`)}
	waitFor(t, sub, "idle", func(e AppEvent) bool { return e.T == EvState && e.State == StateIdle })
	if n := len(f.sentPrompts()); n != 2 {
		t.Fatalf("nothing more should be sent, driver got %v", f.sentPrompts())
	}
}

// A steer the turn never reached (it ended after its last tool) is run by the
// CLI as a turn of its own. The result must not idle the session, and the
// steer's "started" must open that turn like a sent prompt.
func TestSendNowMissedTurnBecomesNextTurn(t *testing.T) {
	f, s, sub := steerable(t)
	defer s.Close()
	id := queuedID(t, sub)
	if err := s.SendNow(id); err != nil {
		t.Fatal(err)
	}
	waitPrompts(t, f, 2)
	uuid := f.steers[0]

	f.events <- claude.Event{Kind: claude.EventResult, Raw: json.RawMessage(`{"subtype":"success"}`)}
	got := waitFor(t, sub, "result", func(e AppEvent) bool { return e.T == EvResult })
	for _, e := range got {
		if e.T == EvState && e.State == StateIdle {
			t.Fatalf("result with a steer outstanding must not go idle: %+v", got)
		}
	}

	f.events <- lifecycle(uuid, "started")
	got = waitFor(t, sub, "new turn", func(e AppEvent) bool { return e.T == EvState && e.State == StateRunning })
	var user *AppEvent
	for i := range got {
		if got[i].T == EvUser {
			user = &got[i]
		}
	}
	if user == nil || user.Text != "also do this" || user.Steer {
		t.Fatalf("want an ordinary user turn for the missed steer, got %+v", got)
	}

	f.events <- claude.Event{Kind: claude.EventResult, Raw: json.RawMessage(`{"subtype":"success"}`)}
	waitFor(t, sub, "idle", func(e AppEvent) bool { return e.T == EvState && e.State == StateIdle })
}

// Stop drops a steer the CLI has not read yet, and a cancelled steer that a
// result was held open for ends the turn rather than leaving it running.
func TestSendNowCancelledEndsHeldTurn(t *testing.T) {
	f, s, sub := steerable(t)
	defer s.Close()
	id := queuedID(t, sub)
	_ = s.SendNow(id)
	waitPrompts(t, f, 2)
	uuid := f.steers[0]
	f.events <- claude.Event{Kind: claude.EventResult, Raw: json.RawMessage(`{"subtype":"success"}`)}
	waitFor(t, sub, "result", func(e AppEvent) bool { return e.T == EvResult })
	f.events <- lifecycle(uuid, "cancelled")
	waitFor(t, sub, "idle", func(e AppEvent) bool { return e.T == EvState && e.State == StateIdle })
}

func TestStopDropsSteer(t *testing.T) {
	f, s, sub := steerable(t)
	defer s.Close()
	id := queuedID(t, sub)
	_ = s.SendNow(id)
	waitPrompts(t, f, 2)
	if err := s.Interrupt(); err != nil {
		t.Fatal(err)
	}
	s.mu.Lock()
	left, held := len(s.queue), s.steerTurnOver
	s.mu.Unlock()
	if left != 0 || held {
		t.Fatalf("stop must clear steers too: queue=%d held=%v", left, held)
	}
}

// A CLI that cannot report a steer's fate is refused rather than guessed at.
func TestSendNowNeedsLifecycle(t *testing.T) {
	f := newFakeDriver()
	s := newSession("s1", "/tmp/p", "", f)
	defer s.Close()
	_, _, sub := s.Attach(0)
	_ = s.Prompt("long task", nil, nil)
	_ = s.Prompt("also do this", nil, nil)
	id := queuedID(t, sub)
	if err := s.SendNow(id); err != ErrCannotSteer {
		t.Fatalf("want ErrCannotSteer, got %v", err)
	}
	if got := f.sentPrompts(); len(got) != 1 {
		t.Fatalf("nothing may be written, driver got %v", got)
	}
}

// A guest may hurry its own queued message, never the owner's.
func TestSendNowFromGuestOnlyOwn(t *testing.T) {
	_, s, sub := steerable(t)
	defer s.Close()
	id := queuedID(t, sub)
	if err := s.SendNowFrom(id, FromGuest); err != ErrNotYours {
		t.Fatalf("want ErrNotYours, got %v", err)
	}
}
