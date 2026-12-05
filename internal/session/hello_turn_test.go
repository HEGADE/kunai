package session

import "testing"

// A client opening a session mid-turn could only start its clock at the
// moment it attached, so every open read "Working 0:00" and the sidebar
// counted from zero. The hello carries when the turn really began.
func TestHelloCarriesTheRunningTurnsStart(t *testing.T) {
	f := newFakeDriver()
	s := newSession("clock", "/tmp/p", "", f)
	defer s.Close()

	hello, _, _ := s.Attach(0)
	if hello.TurnStartedAt != 0 {
		t.Fatalf("an idle session's hello claims a turn began at %d", hello.TurnStartedAt)
	}

	if err := s.Prompt("go", nil, nil); err != nil {
		t.Fatal(err)
	}
	waitPrompts(t, f, 1)
	started := s.Meta().TurnStartedAt
	if started == 0 {
		t.Fatal("the turn has no start time")
	}
	hello, _, _ = s.Attach(0)
	if hello.TurnStartedAt != started {
		t.Fatalf("hello.TurnStartedAt = %d, want the turn's own start %d", hello.TurnStartedAt, started)
	}
}
