package server

import (
	"context"
	"crypto/rand"
	"errors"
	"fmt"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"time"
)

// Subscription usage: the same two numbers `claude`'s /usage prints, for the
// machine's default account, on the dashboard. A `rate_limit_info` frame only
// carries a window's reset time and whether a turn was rejected, so the "how
// full is it" half has to come from the account.
//
// We ask the CLI rather than the account's HTTP endpoint, and the reason is
// credentials: the CLI already knows how to read its own login, which on macOS
// lives in the Keychain rather than a file. Shelling out means kunai never
// touches that login at all, so it can never rotate a token out from under a
// running session or drop a field and log the account out. That safety is worth
// the costs, which are real: a couple of seconds per poll, and prose to parse
// instead of JSON. `/usage` is free (no model call, no tokens).
const (
	// The CLI is the slow part, and a window moves slowly: poll about as often
	// as the number can meaningfully change, never once per dashboard paint.
	usageTTL = 60 * time.Second
	// A cold CLI start is ~2s; leave room without hanging the dashboard.
	usageTimeout = 30 * time.Second
	// A failure is cached far more briefly than an answer. Holding a transient
	// error for a full minute means a blank meter for a minute, which reads as
	// broken; retrying soon costs one cheap CLI run.
	usageFailTTL = 10 * time.Second
)

// UsageWindow is one quota window's fill. Mirrors web/src/lib/types.ts.
type UsageWindow struct {
	Percent  float64 `json:"percent"`             // 0-100
	ResetsAt int64   `json:"resets_at,omitempty"` // unix seconds; 0 = unknown
	// WindowSecs is how long the window is, so a client names it by what it
	// is rather than by which slot it landed in: a ChatGPT plan's single
	// ~30-day window sits in the long slot and is not "Weekly". 0 = unknown.
	WindowSecs int64 `json:"window_secs,omitempty"`
}

// The two windows a Claude subscription has.
const (
	claudeSessionSecs = 5 * 60 * 60
	claudeWeekSecs    = 7 * 24 * 60 * 60
)

// Usage is the account's quota picture. A nil window means the CLI did not
// report that limit, which the UI shows as absent rather than as zero: an empty
// meter and an unknown one are not the same claim.
type Usage struct {
	Session   *UsageWindow `json:"session,omitempty"` // rolling 5-hour
	Weekly    *UsageWindow `json:"weekly,omitempty"`  // rolling 7-day
	FetchedAt int64        `json:"fetched_at"`        // unix seconds
	// CLI names the account these numbers belong to, so a client showing more
	// than one cannot mislabel them. Stamped per response, not cached.
	CLI string `json:"cli,omitempty"`
}

// usageRun shells the CLI. Injectable for the same reason guardian.go routes
// privileged commands through execRun: a test asserts the exact command instead
// of spawning a real claude.
//
// env is the WHOLE environment (accountAuthEnv), not additions to kunai's own:
// appending meant a kunai started from inside a Claude session inherited that
// session's CLAUDE_CONFIG_DIR, and the default account's quota was then read
// from whichever account had launched kunai.
var usageRun = func(ctx context.Context, bin string, env []string, dir string, args ...string) ([]byte, error) {
	cmd := exec.CommandContext(ctx, bin, args...)
	cmd.Env = env
	cmd.Dir = dir
	return cmd.Output()
}

// What `/usage` prints. Only these two lines matter; the CLI also prints a
// per-model week and a local-activity breakdown, which we ignore. The separator
// is a middle dot, and the reset half is absent on a window nobody has used yet
// ("Current session: 0% used"). Matched loosely (case, indent, separator) so a
// cosmetic change to the prose does not blank every meter.
//
// Anything may sit between "used" and the reset: CLI 2.1.345 added how far into
// the window you are ("8% used · 38m of 5h · resets Dec 12, 6am"), and a match
// that wanted the reset straight after "used" read no line at all, so every
// Claude account reported "Unreadable" with its numbers printed right there.
var (
	reSession = regexp.MustCompile(`(?mi)^[ \t]*Current session:\s*([\d.]+)%\s*used(?:[^\n]*?\bresets?[ \t]+([^\n]+?)|[^\n]*?)[ \t\r]*$`)
	reWeekly  = regexp.MustCompile(`(?mi)^[ \t]*Current week \(all models\):\s*([\d.]+)%\s*used(?:[^\n]*?\bresets?[ \t]+([^\n]+?)|[^\n]*?)[ \t\r]*$`)
)

// parseResetAt reads the CLI's reset, "Jul 17, 10:29pm (Asia/Kolkata)". Returns
// 0 when it cannot be read, which the UI shows as an unknown reset rather than
// a wrong one.
//
// The CLI drops the minutes on the hour: a reset at four prints "Dec 6, 4am",
// not "Dec 6, 4:00am". Only the minutes form used to be accepted, so every
// window that happened to reset on the hour (most 5-hour windows, and a weekly
// one that started on the hour) read "reset time unknown" beside rows on the
// same machine that had one. Both forms are read, and so are a bare time ("4am",
// later today or tomorrow) and a bare date, in case the CLI shortens further.
//
// The CLI prints no year. A reset is always ahead of now (five hours or seven
// days), so the year that puts it there is the right one; the only ambiguity is
// a window spanning New Year, which this resolves the same way.
func parseResetAt(s string, now time.Time) int64 {
	s = strings.TrimSpace(s)
	if s == "" {
		return 0
	}
	loc := time.Local
	if i := strings.LastIndex(s, "("); i >= 0 && strings.HasSuffix(s, ")") {
		if l, err := time.LoadLocation(strings.TrimSpace(s[i+1 : len(s)-1])); err == nil {
			loc = l
		}
		s = strings.TrimSpace(s[:i])
	}
	s = normalizeReset(s)
	nowIn := now.In(loc)
	for _, layout := range []string{"Jan 2, 3:04pm", "Jan 2, 3pm", "Jan 2, 15:04", "Jan 2"} {
		t, err := time.ParseInLocation(layout, s, loc)
		if err != nil {
			continue
		}
		t = time.Date(nowIn.Year(), t.Month(), t.Day(), t.Hour(), t.Minute(), 0, 0, loc)
		if t.Before(now.Add(-24 * time.Hour)) {
			t = t.AddDate(1, 0, 0)
		}
		return t.Unix()
	}
	// A bare time is a reset later today, or tomorrow once that hour has gone.
	for _, layout := range []string{"3:04pm", "3pm", "15:04"} {
		t, err := time.ParseInLocation(layout, s, loc)
		if err != nil {
			continue
		}
		t = time.Date(nowIn.Year(), nowIn.Month(), nowIn.Day(), t.Hour(), t.Minute(), 0, 0, loc)
		if t.Before(now.Add(-time.Hour)) {
			t = t.AddDate(0, 0, 1)
		}
		return t.Unix()
	}
	return 0
}

// normalizeReset folds the spellings a reset might take into the few layouts
// parseResetAt tries: "Dec 6 at 4 AM" and "dec 6, 4am" both become "Dec 6, 4am".
func normalizeReset(s string) string {
	s = strings.ToLower(strings.Join(strings.Fields(s), " "))
	s = strings.TrimPrefix(s, "at ")
	s = strings.TrimPrefix(s, "on ")
	s = strings.ReplaceAll(s, " at ", ", ")
	s = strings.ReplaceAll(s, " am", "am")
	s = strings.ReplaceAll(s, " pm", "pm")
	// "Dec 6 4am" has lost its comma; the layouts all carry one.
	if f := strings.Fields(s); len(f) == 3 && !strings.HasSuffix(f[1], ",") {
		s = f[0] + " " + f[1] + ", " + f[2]
	}
	// Go's layouts want "Dec", not "dec".
	if len(s) > 0 && s[0] >= 'a' && s[0] <= 'z' {
		s = strings.ToUpper(s[:1]) + s[1:]
	}
	return s
}

func matchWindow(re *regexp.Regexp, out string, now time.Time, secs int64) *UsageWindow {
	m := re.FindStringSubmatch(out)
	if m == nil {
		return nil
	}
	pct, err := strconv.ParseFloat(m[1], 64)
	if err != nil {
		return nil
	}
	return &UsageWindow{Percent: pct, ResetsAt: parseResetAt(m[2], now), WindowSecs: secs}
}

// parseUsage reads `/usage` output. An account that is not on a subscription
// (an API key, say) prints something else entirely and yields no windows, which
// is a quiet absent tile rather than an error.
func parseUsage(out string, now time.Time) *Usage {
	u := &Usage{
		Session:   matchWindow(reSession, out, now, claudeSessionSecs),
		Weekly:    matchWindow(reWeekly, out, now, claudeWeekSecs),
		FetchedAt: now.Unix(),
	}
	if u.Session == nil && u.Weekly == nil {
		return nil
	}
	return u
}

// newSessionID is a v4 UUID for --session-id. We pass our own so we know exactly
// which transcript the poll created, and can remove precisely that one.
func newSessionID() (string, error) {
	var b [16]byte
	if _, err := rand.Read(b[:]); err != nil {
		return "", err
	}
	b[6] = (b[6] & 0x0f) | 0x40 // v4
	b[8] = (b[8] & 0x3f) | 0x80 // variant
	return fmt.Sprintf("%x-%x-%x-%x-%x", b[0:4], b[4:6], b[6:8], b[8:10], b[10:16]), nil
}

// projectSlug is how the CLI names a cwd's transcript folder: the path with its
// separators turned into dashes, so /tmp becomes -tmp.
func projectSlug(dir string) string {
	return strings.ReplaceAll(dir, string(filepath.Separator), "-")
}

// dropTranscript removes the transcript a usage poll just wrote. Every `-p` run
// records one, so without this a 60s poll would bury the Recent list in ~1400
// "/usage" sessions a day. It only ever deletes the id this poll generated: the
// direct path first, then a search, because the folder name follows the CLI's
// slug rule rather than ours.
func dropTranscript(configDir, cwd, id string) {
	root := claudeRoot(configDir)
	if root == "" || id == "" {
		return
	}
	// Retried, because the file is not reliably there when the process that
	// writes it exits. `claude -p` returning does not guarantee its transcript has
	// been flushed, so a single delete on the way out can find nothing, report
	// success by finding nothing, and leave a file that lands a moment later. At
	// a poll a minute that is a Recent list with a fresh entry in it every minute,
	// which is exactly what this function was written to prevent and exactly what
	// was observed: four of them inside five minutes, named after the data dir.
	//
	// A few short attempts rather than one, and the whole thing off the caller's
	// path so a poll never waits on a filesystem. Sessions the Recent list would
	// show are filtered on "was anything ever asked" anyway (see scanHistory), so
	// this is about not littering the disk rather than about the list.
	// The first attempt is synchronous: usually the file is already there, and
	// deleting it on the spot keeps the common case simple to reason about and to
	// test. Only a miss goes on to wait, which is the case that could not be
	// handled inline without making every poll pay for the exception.
	if removeTranscript(root, cwd, id) {
		return
	}
	go func() {
		for i := 0; i < 5; i++ {
			time.Sleep(400 * time.Millisecond)
			if removeTranscript(root, cwd, id) {
				return
			}
		}
	}()
}

// removeTranscript deletes one poll's transcript and reports whether it found
// anything. The direct path first, then a search, because the folder name
// follows the CLI's slug rule rather than ours.
func removeTranscript(root, cwd, id string) bool {
	if err := os.Remove(filepath.Join(root, projectSlug(cwd), id+".jsonl")); err == nil {
		return true
	}
	matches, _ := filepath.Glob(filepath.Join(root, "*", id+".jsonl"))
	found := false
	for _, m := range matches {
		if os.Remove(m) == nil {
			found = true
		}
	}
	return found
}

// usageCache serves the dashboard without shelling the CLI on every paint, and
// serialises the poll so a slow CLI start can never pile up.
//
// Entries are per account. A quota belongs to the login in a config dir, so a
// single shared slot would make two accounts serve each other's numbers and evict
// one another on every poll. Each entry carries its own lock, so a slow poll for
// one account never blocks the dashboard reading another.
type usageCache struct {
	mu      sync.Mutex
	entries map[string]*usageEntry
}

// usageEntry is one account's cached answer.
type usageEntry struct {
	mu  sync.Mutex
	at  time.Time
	val *Usage
	err error
}

func newUsageCache() *usageCache { return &usageCache{entries: map[string]*usageEntry{}} }

// usageKey identifies the account a quota belongs to. The subscription follows
// the login in the config dir rather than the label, so two profiles pointing at
// one dir correctly share an entry, and renaming a profile does not strand its
// cached answer.
func usageKey(p CLIProfile) string { return p.Bin + "\x00" + p.configDir() }

// entryFor returns the account's cache slot, creating it on first use.
func (u *usageCache) entryFor(p CLIProfile) *usageEntry {
	u.mu.Lock()
	defer u.mu.Unlock()
	if u.entries == nil {
		u.entries = map[string]*usageEntry{}
	}
	key := usageKey(p)
	e, ok := u.entries[key]
	if !ok {
		e = &usageEntry{}
		u.entries[key] = e
	}
	return e
}

// fetch shells `claude -p /usage` as the given account and reads the answer.
// cwd is kunai's own data dir: somewhere stable that is ours, so the transcript
// this creates never lands in a project the Recent list cares about.
func (u *usageCache) fetch(ctx context.Context, p CLIProfile, cwd string) (*Usage, error) {
	id, err := newSessionID()
	if err != nil {
		return nil, err
	}
	ctx, cancel := context.WithTimeout(ctx, usageTimeout)
	defer cancel()

	// Ours to clean up whether the run worked or not, from the folder the CLI
	// actually wrote it to. The default account runs with no CLAUDE_CONFIG_DIR
	// (accountAuthEnv), so its transcript is under ~/.claude even when kunai
	// itself inherited one; claudeRoot("") would look in the inherited dir and
	// leave a /usage session in Recent every minute.
	cfg := p.configDir()
	if cfg == "" {
		if home, err := os.UserHomeDir(); err == nil {
			cfg = filepath.Join(home, ".claude")
		}
	}
	defer dropTranscript(cfg, cwd, id)

	out, err := usageRun(ctx, p.Bin, accountAuthEnv(p), cwd, "-p", "--session-id", id, "/usage")
	if err == nil {
		if usage := parseUsage(string(out), time.Now()); usage != nil {
			return usage, nil
		}
	}
	// No numbers. Say why in terms of the account, not the parser: a signed-out
	// account exits cleanly and prints a cost summary instead, which used to
	// reach the dashboard as "no usage in CLI output".
	if err != nil && errors.Is(ctx.Err(), context.DeadlineExceeded) {
		err = fmt.Errorf("%w: %v", context.DeadlineExceeded, err)
	}
	return nil, &usageTroubleErr{claudeTrouble(ctx, p, string(out), err)}
}

// get returns the cached usage, refetching at most once per usageTTL. A failure
// is held only briefly (usageFailTTL) so a blip clears itself, while still not
// re-shelling the CLI on every paint.
func (u *usageCache) get(ctx context.Context, p CLIProfile, cwd string) (*Usage, error) {
	e := u.entryFor(p)
	e.mu.Lock()
	defer e.mu.Unlock()
	ttl := usageTTL
	if e.err != nil && !troubleOf(e.err).Settled {
		// A blip clears itself fast; a signed-out account does not, and asking
		// every ten seconds would only shell the CLI twice for the same answer.
		ttl = usageFailTTL
	}
	if time.Since(e.at) < ttl {
		return e.val, e.err
	}
	e.val, e.err = u.fetch(ctx, p, cwd)
	e.at = time.Now()
	return e.val, e.err
}

// usagePollLoop keeps the scheduler's window reset times fresh from /usage, the
// same source the dashboard shows. Without it a reset job could only learn a
// reset from a live session's rate_limit frame, which is rare and lost on every
// restart, so a "fire after reset" job often armed late (to the next window) or
// never armed to the reset the user actually set it for. /usage knows the real
// reset every minute regardless of any session, so feeding it here is what makes
// reset jobs reliable.
//
// It runs only while a reset job exists: with none, there is nothing to feed and
// no reason to shell the CLI. First poll is soon after boot so a job that was
// waiting when we last died re-learns its reset quickly; after that the cadence
// is slow, because reset times move on the scale of hours.
func (s *Server) usagePollLoop(ctx context.Context) {
	timer := time.NewTimer(20 * time.Second)
	defer timer.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-timer.C:
		}
		s.feedSchedulerResets(ctx)
		// While X-ray events are being sent, the same tick reads what the
		// transcripts gained, so new calls flow without the Usage page open.
		// A warm scan reads only new bytes and writes nothing when idle.
		if s.xrayExport != nil && s.xrayExport.Wants() && s.usageStats.Stale(usageMaxAge) {
			s.usageStats.Refresh()
		}
		timer.Reset(5 * time.Minute)
	}
}

// feedSchedulerResets hands the current window reset times to the scheduler, so
// a reset-triggered job arms to the real reset. Does nothing (and skips the CLI)
// when no reset job is waiting. The window keys are the scheduler's own,
// "five_hour" for the session window and "seven_day" for the weekly one.
func (s *Server) feedSchedulerResets(ctx context.Context) {
	if s.sched == nil || !s.sched.HasResetJobs() {
		return
	}
	u, err := s.usage.get(ctx, s.resolveCLI(""), s.cfg.DataDir)
	if err != nil || u == nil {
		return
	}
	if u.Session != nil && u.Session.ResetsAt > 0 {
		s.sched.NoteReset("five_hour", u.Session.ResetsAt)
	}
	if u.Weekly != nil && u.Weekly.ResetsAt > 0 {
		s.sched.NoteReset("seven_day", u.Weekly.ResetsAt)
	}
}

// handleUsage serves one account's quota windows. ?cli=<name> picks the account;
// an omitted or unknown name means the machine's default, which is what a
// single-account machine and any older client ask for. Quota is per-account, and
// a machine can now run several, so "which account is this" has to be a parameter
// rather than an assumption: switching a session to the work account is only a
// real choice if you can see whether the work account has room.
func (s *Server) handleUsage(w http.ResponseWriter, r *http.Request) {
	p := s.resolveCLI(r.URL.Query().Get("cli"))
	// A proxy provider has no Anthropic subscription window, and shelling `/usage`
	// against the proxy would only burn ~2s and leave a stray transcript. For a
	// Codex provider, though, the ChatGPT account has real quota windows we can
	// read from OpenAI's usage endpoint; other providers stay unavailable.
	if isProxyProfile(p) {
		// trouble carries the poll's own reason when it has one. A dead login is not
		// "this provider has no quota", and answering with the generic sentence made
		// the two look identical on the dashboard while the actionable one went to
		// the log instead of to the person who could act on it.
		var trouble *usageTrouble
		if prov := s.providerNamed(p.Name); prov != nil && isCodexModel(providerDisplayModel(*prov)) {
			if u := s.codexUC.get(r.Context(), s.cfg.DataDir); u != nil {
				out := *u
				out.CLI = p.Name
				writeJSON(w, http.StatusOK, out)
				return
			}
			if why := s.codexUC.reason(); why != "" {
				t := providerTrouble(why, s.codexUC.signedOut(), "sign in to Codex again from Providers")
				trouble = &t
			}
		}
		// A Grok provider: paid accounts have credit billing; a free tier has only the
		// token quota the proxy captured from a 429.
		if prov := s.providerNamed(p.Name); prov != nil && isGrokModel(providerDisplayModel(*prov)) {
			u := s.grokUC.get(r.Context())
			if u == nil && s.nativeGrok != nil {
				u = s.nativeGrok.freeQuotaUsage()
			}
			if u != nil {
				out := *u
				out.CLI = p.Name
				writeJSON(w, http.StatusOK, out)
				return
			}
			switch {
			case s.grokUC.signedOut():
				t := providerTrouble(s.grokUC.reason(), true, "sign in to Grok again from Providers")
				trouble = &t
			case s.grokUC.freeTier():
				trouble = &usageTrouble{Status: troubleNoQuota, Detail: s.grokUC.reason()}
			case s.grokUC.reason() != "":
				t := providerTrouble(s.grokUC.reason(), false, "")
				trouble = &t
			}
		}
		if prov := s.providerNamed(p.Name); trouble == nil && prov != nil && providerKind(*prov) == glmKind {
			trouble = &usageTrouble{Status: troubleNoQuota, Detail: glmUsageNote}
		}
		if trouble == nil {
			trouble = &usageTrouble{Status: troubleNoQuota, Detail: "usage not available for this provider"}
		}
		writeJSON(w, http.StatusOK, trouble.body(p.Name))
		return
	}
	usage, err := s.usage.get(r.Context(), p, s.cfg.DataDir)
	if err != nil || usage == nil {
		// Never a 500: the account may be signed out, on an API key, or the CLI
		// may be missing, and the client shows that as the account's state.
		writeJSON(w, http.StatusOK, troubleOf(err).body(p.Name))
		return
	}
	// Stamp the account on a copy: the cached value is shared, and two profiles
	// may point at one config dir under different names.
	out := *usage
	out.CLI = p.Name
	writeJSON(w, http.StatusOK, out)
}
