package session

// A move to another account that is waiting for the turn to end.
//
// Moving a session respawns its `claude` process, and the process is the turn:
// moving mid-turn killed whatever the agent was doing (a command half run, a
// file half written) and dropped the reply. So a move asked for while a turn
// runs waits for that turn to end, and this is the state that says so: the
// composer shows where the session is about to go, and a client attaching in
// the meantime learns it from hello. The move itself is the server's
// (accountswitch.go); the session only records and announces it.

// SetPendingAccount records the account the session moves to when its turn
// ends, and tells every attached client. "" withdraws it.
func (s *Session) SetPendingAccount(name string) {
	s.mu.Lock()
	if s.pendingCLI == name {
		s.mu.Unlock()
		return
	}
	s.pendingCLI = name
	s.mu.Unlock()
	s.broadcast(AppEvent{T: EvAccountPending, PendingCLI: name})
}

// PendingAccount is the account a waiting move goes to, "" when none waits.
func (s *Session) PendingAccount() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.pendingCLI
}

// Busy reports whether a turn is running, including one stopped on a
// permission ask: the same turn, paused, and just as much cut off by a respawn.
func (s *Session) Busy() bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.state == StateRunning || s.state == StateAwaiting
}
