package session

import (
	"encoding/json"
	"sync/atomic"
	"testing"
	"time"

	"github.com/hegade/kunai/internal/claude"
)

func endTurnOK(f *fakeDriver) {
	f.events <- claude.Event{Kind: claude.EventResult, Raw: json.RawMessage(`{"subtype":"success"}`)}
}

// stillSent asserts the driver has received exactly n prompts after a beat,
// i.e. nothing else slipped through.
func stillSent(t *testing.T, f *fakeDriver, n int) {
	t.Helper()
	time.Sleep(50 * time.Millisecond)
	if got := f.sentPrompts(); len(got) != n {
		t.Fatalf("driver got %v, want exactly %d prompts", got, n)
	}
}

// The case that matters: a turn is running, a prompt is queued behind it, and a
// terminal opens the same conversation. The running turn finishes; the queued
// prompt must NOT go to the CLI when it ends. Dismissing releases it.
func TestQueuedPromptHeldWhenForeignWriterAppearsAtTurnEnd(t *testing.T) {
	f := newFakeDriver()
	s := newSession("s1", "/tmp/p", "", f)
	defer s.Close()
	_, _, sub := s.Attach(0)

	var terminalOpen atomic.Bool
	checks := atomic.Int32{}
	s.SetElsewhereCheck(func() (*Elsewhere, time.Time) {
		checks.Add(1)
		if terminalOpen.Load() {
			return &Elsewhere{Terminal: true, PID: 4242}, time.Now().Add(-12 * time.Second)
		}
		return nil, time.Time{}
	})

	if err := s.Prompt("first", nil, nil); err != nil {
		t.Fatal(err)
	}
	waitPrompts(t, f, 1)
	if err := s.Prompt("second", nil, nil); err != nil {
		t.Fatal(err)
	}
	terminalOpen.Store(true)
	endTurnOK(f)

	ev := waitFor(t, sub, "elsewhere", func(e AppEvent) bool { return e.T == EvElsewhere })
	got := ev[len(ev)-1].Elsewhere
	if got == nil || !got.Terminal || got.PID != 4242 || got.AgoMS < 11000 {
		t.Fatalf("announcement = %+v", got)
	}
	stillSent(t, f, 1)
	if checks.Load() == 0 {
		t.Fatal("the boundary check never ran")
	}
	// A late attach learns it from hello.
	hello, _, sub2 := s.Attach(0)
	defer s.Detach(sub2)
	if hello.Elsewhere == nil || hello.Elsewhere.PID != 4242 {
		t.Fatalf("hello.Elsewhere = %+v", hello.Elsewhere)
	}

	terminalOpen.Store(false)
	s.DismissElsewhere()
	if got := waitPrompts(t, f, 2); got[1] != "second" {
		t.Fatalf("after dismiss the driver got %v", got)
	}
	waitFor(t, sub, "release", func(e AppEvent) bool { return e.T == EvElsewhere && e.Elsewhere == nil })
}

// A prompt typed while held waits in the queue even though nothing is
// running, and Send now does not slip it into a turn.
func TestPromptWhileHeldIsQueued(t *testing.T) {
	f := newFakeDriver()
	s := newSession("s1", "/tmp/p", "", f)
	defer s.Close()
	_, _, sub := s.Attach(0)
	f.events <- claude.Event{Kind: claude.EventInit, Raw: json.RawMessage(`{"capabilities":["msg_lifecycle_v1"]}`)}
	waitFor(t, sub, "idle", func(e AppEvent) bool { return e.T == EvState && e.State == StateIdle })

	s.SetElsewhere(Elsewhere{Terminal: true, PID: 7}, time.Time{})
	if err := s.Prompt("typed while held", nil, nil); err != nil {
		t.Fatal(err)
	}
	q := waitFor(t, sub, "queued", func(e AppEvent) bool { return e.T == EvQueued })
	if err := s.SendNow(q[len(q)-1].QueueID); err != nil {
		t.Fatal(err)
	}
	stillSent(t, f, 0)
	if !s.HeldElsewhere() {
		t.Fatal("hold lost")
	}
	s.DismissElsewhere()
	if got := waitPrompts(t, f, 1); got[0] != "typed while held" {
		t.Fatalf("got %v", got)
	}
}

// A resumed session sits in "starting" until its first prompt. A prompt held
// then, and released, must still be sent: nothing else would wake it.
func TestHeldWhileStartingDrainsOnDismiss(t *testing.T) {
	f := newFakeDriver()
	s := newSession("s1", "/tmp/p", "", f)
	defer s.Close()
	s.SetElsewhere(Elsewhere{PID: 9}, time.Time{})
	if err := s.Prompt("hello", nil, nil); err != nil {
		t.Fatal(err)
	}
	stillSent(t, f, 0)
	s.DismissElsewhere()
	waitPrompts(t, f, 1)
}

// With nothing elsewhere the boundary check is consulted and changes nothing:
// the ordinary queue still drains by itself.
func TestNoForeignWriterLeavesQueueAlone(t *testing.T) {
	f := newFakeDriver()
	s := newSession("s1", "/tmp/p", "", f)
	defer s.Close()
	s.SetElsewhereCheck(func() (*Elsewhere, time.Time) { return nil, time.Time{} })
	_ = s.Prompt("a", nil, nil)
	waitPrompts(t, f, 1)
	_ = s.Prompt("b", nil, nil)
	endTurnOK(f)
	waitPrompts(t, f, 2)
}

// Continuing as a copy moves what was held to the new session, which is a
// fork of this conversation, and closes this one.
func TestForkMovesHeldPrompts(t *testing.T) {
	f := newFakeDriver()
	old := newSession("old-id", t.TempDir(), "", f)
	m := NewManager()
	m.sessions[old.ID] = old
	old.SetElsewhere(Elsewhere{Terminal: true, PID: 5}, time.Time{})
	_ = old.Prompt("held one", nil, nil)
	_ = old.Prompt("held two", nil, nil)

	old.mu.Lock()
	n := len(old.queue)
	old.mu.Unlock()
	if n != 2 {
		t.Fatalf("queue = %d, want 2", n)
	}

	// Manager.Fork spawns a real CLI, so the moving parts are checked here:
	// the queue leaves in order with its content, and comes back on failure.
	qs := old.takeQueue()
	if len(qs) != 2 || qs[0].Text != "held one" || qs[1].Text != "held two" || qs[0].ID != "" {
		t.Fatalf("took %+v", qs)
	}
	old.restoreQueue(qs)
	old.mu.Lock()
	n = len(old.queue)
	old.mu.Unlock()
	if n != 2 {
		t.Fatalf("restored queue = %d, want 2", n)
	}
	old.Close()
}

// A fork that has not run yet is respawned as a fork again, never fresh and
// never as a resume of the original.
func TestRespawnSpecCarriesFork(t *testing.T) {
	f := newFakeDriver()
	s := newSession("copy", t.TempDir(), "", f)
	defer s.Close()
	s.forkFrom, s.forkAt = "orig", "msg"
	sp := specOf(s)
	if sp.forkFrom != "orig" || sp.forkAt != "msg" {
		t.Fatalf("spec = %+v", sp)
	}
}

// Fork refuses while a turn runs: the copy would miss the rest of it, and
// closing the session to make it would cut the turn off.
func TestForkRefusedWhileRunning(t *testing.T) {
	f := newFakeDriver()
	s := newSession("busy", t.TempDir(), "", f)
	m := NewManager()
	m.sessions[s.ID] = s
	defer s.Close()
	_ = s.Prompt("work", nil, nil)
	if _, err := m.Fork(t.Context(), "busy", "", func(string, string) []SeedTurn { return nil }, nil); err != ErrForkBusy {
		t.Fatalf("err = %v, want ErrForkBusy", err)
	}
}

// The hold is live-only: a replay must never re-announce a hold that has since
// been released, or one with an age measured minutes ago. hello is the truth.
func TestElsewhereIsNotReplayed(t *testing.T) {
	f := newFakeDriver()
	s := newSession("s1", "/tmp/p", "", f)
	defer s.Close()
	s.SetElsewhere(Elsewhere{Terminal: true, PID: 3}, time.Now())
	s.DismissElsewhere()
	hello, backlog, sub := s.Attach(0)
	defer s.Detach(sub)
	for _, ev := range backlog {
		if ev.T == EvElsewhere {
			t.Fatalf("an elsewhere event was replayed: %+v", ev)
		}
	}
	if hello.Elsewhere != nil {
		t.Fatalf("hello still reports a released hold: %+v", hello.Elsewhere)
	}
}
