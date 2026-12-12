package session

// What the session layer knows about delegation: that one session can be the
// CHILD of another, that a child's cost belongs to the parent's bill, and that
// stopping a parent has to reach the children it started.
//
// The delegation itself (which account, which tools, waiting for the answer)
// lives in internal/delegate and the server. This file is only the three facts
// that have to be true of a Session for that to work, and each one is here
// because getting it wrong elsewhere would be silent:
//
//   - Parent is spawn-time and carried by spawnSpec, so a respawned child (an
//     effort change, a failover) is still a child and still has no way to
//     delegate further. Depth is enforced on this field.
//   - The hooks are the MANAGER's, not the session's, because a respawn builds a
//     new Session under the same id: a hook hung on the old object would be lost
//     the first time a child changed account, and the parent would wait the full
//     timeout for an answer that had already arrived.
//   - A child's spend is added to the parent's next turn result and to its
//     running total, because the parent's CLI never sees it: the child ran in a
//     different process, often on a different provider, and a parent that read
//     $0.04 for a turn that spent $1.20 through a delegate is the footer lying.

// TurnOutcome is what one finished turn produced, as a caller collecting it
// needs it: the words, whether it failed, and what it cost.
type TurnOutcome struct {
	Text         string
	IsError      bool
	Message      string // the result subtype ("success", "error_max_turns", ...)
	CostUSD      float64
	DurationMs   int64
	NewTokens    int64
	CachedTokens int64
	OutputTokens int64
}

// SetTurnResultHook registers a callback for the end of every turn of every
// session this manager runs, including ones created later and respawns.
// Called on its own goroutine, never on the event pump.
func (m *Manager) SetTurnResultHook(fn func(id string, out TurnOutcome)) {
	m.mu.Lock()
	m.onResult = fn
	m.mu.Unlock()
}

// SetStopHook registers a callback for every deliberate stop of a session (the
// Stop button, a thermal stop): the delegate registry uses it to stop a
// parent's children with it.
func (m *Manager) SetStopHook(fn func(id string)) {
	m.mu.Lock()
	m.onStop = fn
	m.mu.Unlock()
}

// SetCloseHook registers a callback for a session being closed on purpose, so
// the children of a session that is ended stop with it rather than running on
// with nobody to answer to.
func (m *Manager) SetCloseHook(fn func(id string)) {
	m.mu.Lock()
	m.onClose = fn
	m.mu.Unlock()
}

func (m *Manager) hooks() (onResult func(string, TurnOutcome), onStop func(string)) {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.onResult, m.onStop
}

// Parent is the session that delegated this one, or "" for an ordinary session.
func (s *Session) Parent() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.parent
}

// AddDelegatedCost bills a child's spend to this session: it is folded into the
// next turn result (so the footer of the turn that delegated says what the turn
// really cost) and into the running total SpentUSD reports.
//
// A child that answers after the parent's turn has ended (a delegation that did
// not wait) lands on the parent's next turn instead, which is the honest
// direction: it is counted once, late, rather than never.
func (s *Session) AddDelegatedCost(usd float64) {
	if usd <= 0 {
		return
	}
	s.mu.Lock()
	s.delegatedUSD += usd
	s.delegatedPending += usd
	s.mu.Unlock()
}

// spentLocked is everything this session has cost: its own CLI's running total
// plus whatever its delegates spent.
func (s *Session) spentLocked() float64 { return s.lastCostUSD + s.delegatedUSD }

// fireResultHook reports a finished turn to the manager's listener. Called from
// the pump with the result event already built, under no lock.
func (s *Session) fireResultHook(res AppEvent) {
	s.mu.Lock()
	fn, text := s.onResult, s.lastText
	s.mu.Unlock()
	if fn == nil {
		return
	}
	out := TurnOutcome{
		Text: text, IsError: res.IsError, Message: res.Message,
		CostUSD: res.CostUSD, DurationMs: res.DurationMs,
		NewTokens: res.NewTokens, CachedTokens: res.CachedTokens, OutputTokens: res.OutputTokens,
	}
	go fn(s.ID, out)
}

func (s *Session) fireStopHook() {
	s.mu.Lock()
	fn := s.onStop
	s.mu.Unlock()
	if fn != nil {
		go fn(s.ID)
	}
}
