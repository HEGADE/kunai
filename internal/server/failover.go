package server

// Account auto-failover (opt-in, per machine). When the active account hits its
// usage wall mid-turn, kunai rolls the session onto the account with the most
// headroom -- Claude accounts and non-Claude providers (Codex/Grok) alike -- and
// resends the prompt, so work survives a spent 5-hour or 7-day window instead of
// stopping. Off by default; toggled in Settings and persisted to failover.json.
//
// The pick is deliberately simple and honest (pickFailover): an account's usable
// headroom is its BINDING window -- min(5h-left, 7d-left) -- so "100% of the
// 5-hour but 5% of the weekly" scores 5, not 100, because the weekly is what walls
// you; "70% left" scores 70 and wins. Anything at/under a small floor is treated
// as walled and skipped. Among the usable, most headroom wins, EXCEPT that a
// Claude account with real runway is taken ahead of any provider (see sameBrain):
// moving accounts at a wall should change the bill, not the model.
//
// A failover is not instant, so the session says it is under way (BeginFailover)
// before the decision starts and clears it if it stays put. Without that the
// composer sits on the walled account for several seconds with nothing to report,
// which is how a failover that worked was reported as never having fired. If the
// user moves the session themselves during that window, we stand down: their
// explicit pick outranks ours.
//
// Scope: v1 covers ordinary sessions. A running loop keeps its own limit handling
// (it stops at the wall); loop failover is a follow-up, since it must thread the
// loop's own resume/persistence.

import (
	"context"
	"encoding/json"
	"errors"
	"log"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/hegade/kunai/internal/session"
)

const (
	// failoverFloor is the headroom % below which a window counts as walled, not
	// usable -- switching to an account with ~0 left would just re-reject.
	failoverFloor = 2.0
	// unknownHeadroom is the neutral score for a candidate we could not read usage
	// for (e.g. a Grok free account before its first 429): usable, but ranked below
	// a known-healthy account and above a known-low one. If the guess is wrong the
	// tried-set stops us from picking it twice.
	unknownHeadroom = 50.0
	// sameBrainFloor is the headroom a Claude account needs to be taken in
	// preference to a provider outright. Above it, staying on Claude matters more
	// than a provider's larger percentage; below it, the account is too close to
	// its own wall to be worth the respawn and a provider is the better bet. See
	// sameBrain.
	sameBrainFloor = 20.0
)

// availability is one candidate account's readiness to take a turn right now.
type availability struct {
	Name      string
	Provider  bool    // a non-Claude (Codex/Grok/...) account
	Known     bool    // we have a real usage reading (else Remaining is unknownHeadroom)
	Remaining float64 // headroom 0..100 of the binding (soonest-to-wall) window
	ResetsAt  int64   // when the binding window resets, unix secs (0 = unknown)
}

// pickFailover chooses the best account to fail over to, skipping `current` and
// anything already tried this chain. ok is false when nothing clears the floor --
// the caller then leaves the wall to the normal rate-limit UI rather than churning
// through spent accounts.
func pickFailover(current string, cands []availability, tried map[string]bool) (string, bool) {
	var best availability
	found := false
	for _, c := range cands {
		if strings.EqualFold(c.Name, current) || tried[strings.ToLower(c.Name)] {
			continue
		}
		if c.Remaining < failoverFloor {
			continue
		}
		if !found || betterCandidate(c, best) {
			best, found = c, true
		}
	}
	return best.Name, found
}

// sameBrain reports a candidate we would rather move to before headroom is even
// compared: a real Claude account with enough runway to be worth the switch.
//
// This tier exists because ranking on raw headroom alone produced a bad surprise.
// A Claude session that hit its wall was rolled onto Codex because Codex happened
// to read 85% against the other Claude account's 40%, which silently changed
// which model was answering. Nobody switching accounts at a usage wall wants the
// agent swapped as a side effect; they want the same agent on a different bill.
// The old "prefer Claude on a tie" rule could never help, because two independent
// quota percentages are never exactly equal.
//
// So a provider is the fallback for when no Claude account has runway, which is
// what it was always meant to be, rather than a peer competing on percentage
// points. A Claude account we could not read scores unknownHeadroom and therefore
// still clears this floor, which is the right bias: if the guess is wrong, the
// wall on that account rolls the chain onward and the tried-set stops us
// returning to it.
func sameBrain(c availability) bool {
	return !c.Provider && c.Remaining >= sameBrainFloor
}

// movedByHand reports that the session is no longer on the account it was walled
// on, which can only mean somebody switched it while the decision was in flight.
// Compared case-insensitively, like every other account-name comparison here,
// because a profile name is a label rather than an identifier.
func movedByHand(walledOn, nowOn string) bool {
	return !strings.EqualFold(walledOn, nowOn)
}

// betterCandidate ranks a above b: a Claude account with real runway before any
// provider; then more headroom; then a Claude account over a provider; then the
// sooner reset (more runway ahead once it replenishes).
func betterCandidate(a, b availability) bool {
	if sameBrain(a) != sameBrain(b) {
		return sameBrain(a)
	}
	if a.Remaining != b.Remaining {
		return a.Remaining > b.Remaining
	}
	if a.Provider != b.Provider {
		return !a.Provider
	}
	ar, br := a.ResetsAt, b.ResetsAt
	if ar == 0 {
		ar = 1 << 62
	}
	if br == 0 {
		br = 1 << 62
	}
	return ar < br
}

// availabilityFromUsage reduces a quota reading to a single headroom number: the
// binding window (the one with the least left) is what will wall the account, so
// that window's remaining and reset are what matter.
func availabilityFromUsage(name string, provider bool, u *Usage) availability {
	a := availability{Name: name, Provider: provider}
	if u == nil {
		a.Remaining = unknownHeadroom
		return a
	}
	rem := 100.0
	consider := func(w *UsageWindow) {
		if w == nil {
			return
		}
		r := 100 - w.Percent
		if r < 0 {
			r = 0
		}
		if r < rem {
			rem = r
			a.ResetsAt = w.ResetsAt
		}
	}
	consider(u.Session)
	consider(u.Weekly)
	if u.Session == nil && u.Weekly == nil {
		a.Remaining = unknownHeadroom // a reading with no windows tells us nothing
		return a
	}
	a.Known = true
	a.Remaining = rem
	return a
}

// failoverController owns the opt-in flag and the per-session tried-set, and drives
// the switch when a turn ends against the wall.
type failoverController struct {
	srv *Server

	// candidatesFn gathers current availability; a var so a test can drive the
	// decision through the real tried-set + ranking path without live accounts.
	candidatesFn func(ctx context.Context, cwd string) []availability

	mu      sync.Mutex
	enabled bool
	tried   map[string]map[string]bool // sessionID -> lowercased account names already used this chain
	// deciding holds the sessions a failover is under way for. One wall can end
	// more than one turn (a queued prompt runs straight into it, the process
	// leaves mid-turn after the result), and each turn end used to start its own
	// failover: two moves of one session in the same second, each tripping over
	// the other. The first one answers for the wall; the rest stand aside.
	deciding map[string]bool
}

func newFailoverController(srv *Server) *failoverController {
	fc := &failoverController{srv: srv, tried: map[string]map[string]bool{}, deciding: map[string]bool{}}
	fc.candidatesFn = srv.failoverCandidates
	return fc
}

// decide is the whole choice: fold the current account into the chain's tried-set,
// read every account's availability, and rank. Returns the target to switch to, or
// ok=false when nothing has headroom. Pure of side effects beyond recording the
// current account as tried, so it is exercised end to end in tests.
func (fc *failoverController) decide(ctx context.Context, id, current, cwd string) (string, bool) {
	tried := fc.triedSnapshot(id, current)
	return pickFailover(current, fc.candidatesFn(ctx, cwd), tried)
}

func (fc *failoverController) path() string {
	return filepath.Join(fc.srv.cfg.DataDir, "failover.json")
}

// load re-applies the persisted opt-in at boot (best-effort; default off).
func (fc *failoverController) load() {
	b, err := os.ReadFile(fc.path())
	if err != nil {
		return
	}
	var p struct {
		Enabled bool `json:"enabled"`
	}
	if json.Unmarshal(b, &p) == nil {
		fc.mu.Lock()
		fc.enabled = p.Enabled
		fc.mu.Unlock()
	}
}

func (fc *failoverController) Enabled() bool {
	fc.mu.Lock()
	defer fc.mu.Unlock()
	return fc.enabled
}

func (fc *failoverController) SetEnabled(v bool) {
	fc.mu.Lock()
	fc.enabled = v
	fc.mu.Unlock()
	b, _ := json.Marshal(struct {
		Enabled bool `json:"enabled"`
	}{v})
	_ = os.WriteFile(fc.path(), b, 0o600)
}

// begin claims the failover for id, or reports that one is already under way.
func (fc *failoverController) begin(id string) bool {
	fc.mu.Lock()
	defer fc.mu.Unlock()
	if fc.deciding == nil {
		fc.deciding = map[string]bool{}
	}
	if fc.deciding[id] {
		return false
	}
	fc.deciding[id] = true
	return true
}

func (fc *failoverController) end(id string) {
	fc.mu.Lock()
	delete(fc.deciding, id)
	fc.mu.Unlock()
}

func (fc *failoverController) clearTried(id string) {
	fc.mu.Lock()
	delete(fc.tried, id)
	fc.mu.Unlock()
}

// triedSnapshot returns the chain's tried-set for id with current folded in, so
// pickFailover never re-picks an account already used this chain.
func (fc *failoverController) triedSnapshot(id, current string) map[string]bool {
	fc.mu.Lock()
	defer fc.mu.Unlock()
	set := fc.tried[id]
	if set == nil {
		set = map[string]bool{}
		fc.tried[id] = set
	}
	set[strings.ToLower(current)] = true
	out := make(map[string]bool, len(set))
	for k := range set {
		out[k] = true
	}
	return out
}

func (fc *failoverController) addTried(id, name string) {
	fc.mu.Lock()
	if fc.tried[id] == nil {
		fc.tried[id] = map[string]bool{}
	}
	fc.tried[id][strings.ToLower(name)] = true
	fc.mu.Unlock()
}

// onTurnEnd is the session turn-end hook. A clean turn clears the chain; a turn
// that ended against the wall triggers a failover when enabled.
func (fc *failoverController) onTurnEnd(sess *session.Session, rateLimited, inLoop bool) {
	id := sess.Meta().ID
	if !rateLimited {
		fc.clearTried(id)
		return
	}
	// inLoop comes from the turn rather than from sess.InLoop(): a loop that just
	// stopped against this very wall has already cleared its own state, so asking
	// the session would say "no loop" and roll a loop's session onto another
	// account. Loop failover is deliberately a separate decision.
	if !fc.Enabled() || inLoop {
		log.Printf("failover: session %s hit the wall on %q but is not eligible (enabled=%v, in a loop=%v)",
			id, sess.Meta().CLI, fc.Enabled(), inLoop)
		return
	}

	if !fc.begin(id) {
		log.Printf("failover: session %s hit the wall again while a failover for it is under way; leaving it to that one", id)
		return
	}
	defer fc.end(id)

	ctx, cancel := context.WithTimeout(context.Background(), 60*time.Second)
	defer cancel()

	current := sess.Meta().CLI
	// Announced BEFORE the decision, because the decision is the slow part: it
	// reads each candidate's quota, which for a Claude account is a `/usage`
	// shell. Without this the composer sits on the walled account saying nothing
	// for several seconds, which reads as a feature that did not fire.
	sess.BeginFailover()
	target, ok := fc.decide(ctx, id, current, sess.Cwd)
	if !ok {
		win, reset := sess.LastLimit()
		log.Printf("failover: session %s hit the wall on %q (%s) and no other account has headroom; leaving it for reset %s",
			id, current, win, resetLabel(reset))
		sess.EndFailover("No other account has headroom, so this session stays put.")
		return
	}

	// The session as it stands NOW, not as it was when the turn ended, and asked
	// inside the move's own lock (moveSession), so nothing can move it between
	// the question and the move. Deciding takes seconds, and the obvious thing to
	// do in those seconds is exactly what a person does when they think failover
	// is broken: switch accounts by hand. Their pick outranks ours. Checked
	// before the lock instead, a pick landing while this move copied the
	// transcript was overridden the moment the copy finished.
	var live *session.Session
	var prompt string
	restarted, err := fc.srv.moveSession(ctx, id, fc.srv.resolveCLI(target), "", func(cur *session.Session) error {
		live = cur
		if movedByHand(current, cur.Meta().CLI) {
			return errStoodDown
		}
		prompt = cur.LastPromptText()
		return nil
	})
	switch {
	case errors.Is(err, errSessionGone):
		log.Printf("failover: session %s went away while deciding; nothing to move", id)
		sess.EndFailover("")
		return
	case errors.Is(err, errStoodDown):
		log.Printf("failover: session %s was moved to %q by hand while deciding; standing down", id, live.Meta().CLI)
		sess.EndFailover("")
		live.EndFailover("")
		return
	case err != nil:
		log.Printf("failover: switch %s from %q to %q failed: %v", id, current, target, err)
		live.EndFailover("Could not move this session: " + err.Error())
		return
	}
	fc.addTried(id, target)
	log.Printf("failover: session %s rolled from %q to %q (resending the last prompt)", id, current, target)
	if prompt != "" {
		// Resend on a goroutine: the respawn is async and this hook must not block
		// the turn pump. The new account's turn-end fires the hook again, so a
		// second wall chains to the next account until the tried-set is exhausted.
		go func() { _ = restarted.Prompt(prompt, nil, nil) }()
	}
}

func resetLabel(unix int64) string {
	if unix <= 0 {
		return "unknown"
	}
	return time.Unix(unix, 0).Format("Jan 2 15:04")
}

// failoverCandidates reads current availability for every account and provider on
// this machine. Claude accounts come from the /usage cache; a Codex provider from
// its ChatGPT quota; a Grok provider from the free-tier quota captured on a 429.
// Providers are ranked as first-class candidates, not last resorts.
func (s *Server) failoverCandidates(ctx context.Context, cwd string) []availability {
	var out []availability
	for _, p := range s.cliList() {
		if isProxyProfile(p) {
			continue // a provider that snuck into the account list; handled below
		}
		u, _ := s.usage.get(ctx, p, cwd)
		out = append(out, availabilityFromUsage(p.Name, false, u))
	}
	for _, p := range s.providerList() {
		out = append(out, availabilityFromUsage(p.Name, true, s.providerUsage(ctx, p)))
	}
	return out
}

// handleFailover reads (GET) or sets (POST) the opt-in flag. The setting is
// per-machine, mirroring the awake/thermal toggles.
func (s *Server) handleFailover(w http.ResponseWriter, r *http.Request) {
	if s.failover == nil {
		writeJSON(w, http.StatusOK, map[string]bool{"enabled": false})
		return
	}
	if r.Method == http.MethodPost {
		var body struct {
			Enabled bool `json:"enabled"`
		}
		if err := json.NewDecoder(r.Body).Decode(&body); err != nil {
			writeErr(w, http.StatusBadRequest, "invalid body")
			return
		}
		s.failover.SetEnabled(body.Enabled)
	}
	writeJSON(w, http.StatusOK, map[string]bool{"enabled": s.failover.Enabled()})
}

// providerUsage returns a provider's quota reading, or nil when none is available
// (which availabilityFromUsage treats as neutral headroom).
func (s *Server) providerUsage(ctx context.Context, p Provider) *Usage {
	model := providerDisplayModel(p)
	switch {
	case isCodexModel(model) && s.codexUC != nil:
		return s.codexUC.get(ctx, s.cfg.DataDir)
	case isGrokModel(model) && s.nativeGrok != nil:
		return s.nativeGrok.freeQuotaUsage()
	}
	return nil
}
