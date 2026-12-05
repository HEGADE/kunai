package server

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"sync"
	"time"

	"github.com/creack/pty"
	"github.com/hegade/kunai/internal/session"
)

// In-app account login. Adding a second Claude account used to mean a terminal
// dance: run `CLAUDE_CONFIG_DIR=... claude auth login`, sign in, then hand-enter
// the name and folder in Settings. This drives that same login from the app.
//
// `claude auth login` is a full-screen TUI: it needs a real terminal (nothing
// prints on a plain pipe) and its subscription flow prints an OAuth URL, then
// waits at "Paste code here" for the code the browser hands back. So the driver
// runs it under a PTY, scrapes the one URL out, streams the one code in, and
// verifies the result with `auth status --json`. Two pieces of I/O, no scraping
// of a redrawing UI beyond the initial URL line.

const (
	loginURLTimeout  = 30 * time.Second // wait for the CLI to print its OAuth URL
	loginDoneTimeout = 90 * time.Second // wait for auth to complete after the code is sent
	loginFlowTTL     = 10 * time.Minute // abandon a flow the user walked away from
)

// loginURLSettle is how long to keep reading after an authorize URL appears, in
// case a second one supersedes it. The CLI can print a loopback URL, fail to open
// a browser (there is none under a PTY on a headless service), and then start a
// WHOLE NEW paste-code flow with its own state and PKCE verifier. Taking the first
// URL hands out a link to a flow the CLI is no longer listening on, and the code
// it returns dies at the token exchange with a bare 400. The wait is the cost of
// being sure; a login is not a hot path. A var so a test need not spend it.
var loginURLSettle = 3 * time.Second

// oauthURL matches the authorize link the CLI prints. The class excludes control
// bytes and whitespace so it stops at the terminal escapes around the link (the
// CLI wraps it in an OSC-8 hyperlink, printing the URL twice back to back); we
// want exactly one URL, not the pair joined across the escape.
var oauthURL = regexp.MustCompile(`https://[^\x00-\x20'"<>]*oauth[^\x00-\x20'"<>]*`)

// loginFlow is one in-progress login: the CLI process under a PTY, waiting for a
// code, tied to the account name and config dir it is provisioning.
type loginFlow struct {
	id      string
	name    string
	dir     string
	cmd     *exec.Cmd
	tty     *os.File
	tail    *ptyTail // the CLI's terminal output, for reporting a hang
	started time.Time
	target  CLIProfile // the exact account being authenticated, including custom env
	reauth  bool       // an existing profile must never be registered as a new one
	// loopbackBase is set when the CLI chose the localhost-loopback login flow
	// (newer claude CLIs) rather than paste-code: the local callback endpoint the
	// code must be delivered to, on this machine. Empty means paste-code, where
	// the code is typed into the PTY instead. authState is the OAuth state the
	// authorize URL carried, and BOTH flows need it when the paste arrives without
	// one: loopback puts it back on the callback query, and paste-code appends it
	// to the code, which is the shape the CLI's manual entry demands.
	loopbackBase string
	authState    string

	// A login can complete two ways and a watcher goroutine finalizes whichever
	// happens: the CLI exits because the browser hit its localhost callback
	// directly (no paste needed), or because a pasted code was delivered. finish
	// waits on this; a status poll reads it.
	fmu      sync.Mutex
	finished bool
	profile  CLIProfile
	ferr     error
	waiters  []chan struct{}
}

// finalize records a login's outcome exactly once, registers the account on
// success (so it lands whether the user pasted a code or the browser completed
// it directly), and wakes anyone waiting.
func (f *loginFlow) finalize(prof CLIProfile, err error, register func(CLIProfile)) {
	f.fmu.Lock()
	defer f.fmu.Unlock()
	if f.finished {
		return
	}
	// Publish completion only after registration/cache invalidation. Otherwise
	// the UI can fetch a stale signed-out status immediately after success.
	if err == nil && prof.Name != "" && register != nil {
		register(prof)
	}
	f.finished, f.profile, f.ferr = true, prof, err
	ws := f.waiters
	f.waiters = nil
	for _, ch := range ws {
		close(ch)
	}
}

// awaitDone blocks until the login finalizes or the timeout elapses.
func (f *loginFlow) awaitDone(timeout time.Duration) bool {
	f.fmu.Lock()
	if f.finished {
		f.fmu.Unlock()
		return true
	}
	ch := make(chan struct{})
	f.waiters = append(f.waiters, ch)
	f.fmu.Unlock()
	select {
	case <-ch:
		return true
	case <-time.After(timeout):
		return false
	}
}

func (f *loginFlow) outcome() (CLIProfile, error) {
	f.fmu.Lock()
	defer f.fmu.Unlock()
	return f.profile, f.ferr
}

// loginManager owns in-progress login flows, keyed by a flow id. A flow holds a
// live subprocess, so flows are bounded by a TTL sweep and closed on shutdown.
type loginManager struct {
	mu    sync.Mutex
	flows map[string]*loginFlow
	// bin is the default Claude binary (from the default profile); a new account
	// logs in with the same binary, just a fresh config dir.
	bin      string
	accounts string // <dataDir>/accounts, where new account config dirs live
	// register saves a completed account. It is called from finalize, once, so a
	// login lands whether it finished via a pasted code or the browser completing
	// it directly. Nil is tolerated (tests).
	register func(CLIProfile)
}

func newLoginManager(bin, dataDir string, register func(CLIProfile)) *loginManager {
	return &loginManager{
		flows:    map[string]*loginFlow{},
		bin:      bin,
		accounts: filepath.Join(dataDir, "accounts"),
		register: register,
	}
}

// slug turns an account name into a filesystem-safe folder name.
var slugUnsafe = regexp.MustCompile(`[^a-z0-9]+`)

func accountSlug(name string) string {
	s := slugUnsafe.ReplaceAllString(strings.ToLower(strings.TrimSpace(name)), "-")
	return strings.Trim(s, "-")
}

// start provisions a config dir for `name`, spawns the login TUI under a PTY, and
// returns the flow id plus the OAuth URL the user opens in the browser. The
// process stays alive waiting for the code (see finish).
func (m *loginManager) start(ctx context.Context, name string) (id, url, dir string, err error) {
	slug := accountSlug(name)
	if slug == "" {
		return "", "", "", fmt.Errorf("give the account a name")
	}
	dir = filepath.Join(m.accounts, slug)
	return m.startProfile(ctx, CLIProfile{Name: strings.TrimSpace(name), Bin: m.bin, Dir: dir}, false)
}

// startProfile signs into the existing profile in place. In particular the
// default account must use ~/.claude, and a custom profile keeps its binary,
// config directory and environment instead of getting a new accounts/<slug>.
func (m *loginManager) startProfile(ctx context.Context, profile CLIProfile, reauth bool) (id, url, dir string, err error) {
	dir = profile.configDir()
	if dir != "" {
		if err := os.MkdirAll(dir, 0o700); err != nil {
			return "", "", "", fmt.Errorf("could not create the account folder: %w", err)
		}
	}

	cmd := exec.Command(profile.Bin, "auth", "login", "--claudeai")
	cmd.Env = accountAuthEnv(profile)
	tty, err := pty.Start(cmd)
	if err != nil {
		return "", "", "", fmt.Errorf("could not start the login: %w", err)
	}

	tail := &ptyTail{}
	url, err = readOAuthURL(tty, tail, loginURLTimeout)
	if err != nil {
		_ = cmd.Process.Kill()
		_ = tty.Close()
		_ = cmd.Wait()
		return "", "", "", withTail(err.Error(), tail)
	}

	id, _ = newSessionID() // an opaque handle for this flow; uniqueness is all that matters
	// Detect which login flow the CLI chose. A loopback URL sends the code to a
	// local port on this machine; kunai forwards it there in finish, so a remote
	// browser still works and the user's credentials never leave their browser.
	base, state, loopback := loopbackTarget(url)
	if loopback {
		log.Printf("account login %q: CLI uses localhost loopback (%s); kunai will forward the code", profile.Name, base)
	}
	f := &loginFlow{
		id: id, name: profile.Name, dir: dir, target: profile, reauth: reauth, cmd: cmd, tty: tty, tail: tail, started: time.Now(),
		loopbackBase: base, authState: state,
	}
	m.mu.Lock()
	m.flows[id] = f
	m.mu.Unlock()
	// One watcher finalizes the login however it completes: the CLI exits because
	// a pasted code was delivered, or because the browser hit its localhost
	// callback directly and it finished with no paste at all.
	go m.watch(f)
	return id, url, dir, nil
}

// watch drains the CLI's output and waits for it to exit, then records the
// outcome. It owns the PTY for the flow's life.
func (m *loginManager) watch(f *loginFlow) {
	defer f.tty.Close()
	go func() { _, _ = io.Copy(f.tail, f.tty) }() // keep the CLI unblocked, capture output
	if err := f.cmd.Wait(); err != nil {
		// A cancelled/failed re-login may leave the old credentials in place.
		// Their presence must not turn the unsuccessful login into success.
		f.finalize(CLIProfile{}, withTail("the login did not complete: "+err.Error(), f.tail), nil)
		return
	}
	if ok, why := profileAuthStatus(f.target); ok {
		register := m.register
		if f.reauth {
			register = func(CLIProfile) { forgetAuthStatus() }
		}
		f.finalize(f.target, nil, register)
	} else {
		f.finalize(CLIProfile{}, withTail("the login did not complete: "+why, f.tail), m.register)
	}
}

// loopbackTarget extracts the CLI's local callback endpoint from a scraped
// authorize URL, for the localhost-loopback login flow newer claude CLIs use.
// The code is redirected to a local port on the machine running the CLI, which a
// remote browser can never reach — but kunai runs on that machine, so it can
// deliver the code there itself. Returns the callback base and the OAuth state
// the URL carried, or ok=false for a paste-code URL (no localhost redirect).
func loopbackTarget(authorizeURL string) (base, state string, ok bool) {
	u, err := url.Parse(authorizeURL)
	if err != nil {
		return "", "", false
	}
	q := u.Query()
	// The state is returned even when this is not a loopback URL: the paste-code
	// flow needs it too, to complete a code the user copied without its state.
	state = q.Get("state")
	r, err := url.Parse(q.Get("redirect_uri"))
	if err != nil || r.Host == "" {
		return "", state, false
	}
	switch r.Hostname() {
	case "localhost", "127.0.0.1", "::1":
		return r.String(), state, true
	}
	return "", state, false
}

// pasteCode normalizes what the user pasted into the "<code>#<state>" shape the
// CLI's manual entry requires. The CLI does `let [code, state] = pasted.split("#")`
// and rejects the paste outright if either half is missing, with "Invalid code.
// Please make sure the full code was copied" -- which is exactly what someone sees
// after copying the code off the page and leaving the state behind, an easy thing
// to do when the two are joined by a bare "#".
//
// kunai already knows the state, because it scraped it from the authorize URL it
// handed out, so it completes a half-copied paste rather than bouncing it back at
// the person who now has to go and do the whole sign-in again. A paste that
// already carries a state is passed through untouched.
func pasteCode(pasted, state string) string {
	p := strings.TrimSpace(pasted)
	// A whole callback URL or a "code=...&state=..." fragment: reduce it first, so
	// the same forgiving parse the loopback flow gets applies here too.
	if strings.Contains(p, "code=") {
		if c, s := codeFromPaste(p, state); c != "" {
			p, state = c, s
		}
	}
	if strings.Contains(p, "#") || state == "" {
		return p
	}
	return p + "#" + state
}

// codeFromPaste pulls the OAuth code and state out of whatever the user pasted
// back: the whole failed callback URL, a "code=...&state=..." fragment, or a
// bare code. A bare code takes the state the authorize URL already carried, so
// the user only has to copy the code itself.
func codeFromPaste(pasted, fallbackState string) (code, state string) {
	p := strings.TrimSpace(pasted)
	query := p
	if i := strings.IndexByte(query, '?'); i >= 0 {
		query = query[i+1:] // strip a full URL down to its query
	}
	if q, err := url.ParseQuery(query); err == nil {
		if c := q.Get("code"); c != "" {
			if s := q.Get("state"); s != "" {
				return c, s
			}
			return c, fallbackState
		}
	}
	return p, fallbackState // a bare code
}

// forwardLoopback hands the code to the CLI's local callback server, which then
// exchanges it (it holds the PKCE verifier) and exits. The server binds a
// loopback address; "localhost" can resolve to ::1 while the CLI listens on
// 127.0.0.1 (or the reverse), so both are tried.
func forwardLoopback(base, code, state string) error {
	u, err := url.Parse(base)
	if err != nil {
		return err
	}
	q := u.Query()
	q.Set("code", code)
	if state != "" {
		q.Set("state", state)
	}
	u.RawQuery = q.Encode()

	client := &http.Client{Timeout: 15 * time.Second}
	var lastErr error
	for _, host := range loopbackHosts(u.Host) {
		v := *u
		v.Host = host
		resp, err := client.Get(v.String())
		if err == nil {
			_, _ = io.Copy(io.Discard, resp.Body)
			resp.Body.Close()
			return nil
		}
		lastErr = err
	}
	if lastErr == nil {
		lastErr = fmt.Errorf("no loopback address to reach")
	}
	return lastErr
}

// loopbackHosts lists the addresses to try for a loopback host:port, both
// families, original first.
func loopbackHosts(hostport string) []string {
	host, port, err := net.SplitHostPort(hostport)
	if err != nil {
		return []string{hostport}
	}
	out := []string{hostport}
	for _, h := range []string{"127.0.0.1", "::1"} {
		if h != host {
			out = append(out, net.JoinHostPort(h, port))
		}
	}
	return out
}

// finish streams the pasted code into the waiting login process, waits for it to
// complete, and verifies the result. On success it returns the provisioned
// account's profile; the caller registers it.
func (m *loginManager) finish(id, code string) (CLIProfile, error) {
	m.mu.Lock()
	f := m.flows[id]
	delete(m.flows, id)
	m.mu.Unlock()
	if f == nil {
		return CLIProfile{}, fmt.Errorf("this login expired; start it again")
	}
	// Register the code for redaction before it can reach the captured output,
	// however it is delivered.
	f.tail.hide(code)

	if f.loopbackBase != "" {
		// Loopback flow: the code was redirected to a local port on this machine,
		// so kunai delivers it there rather than typing it into the CLI. This is
		// what lets the user authenticate in their own browser (credentials never
		// leave it) and only the code cross to the machine running the CLI.
		c, st := codeFromPaste(code, f.authState)
		f.tail.hide(c)
		if err := forwardLoopback(f.loopbackBase, c, st); err != nil {
			return CLIProfile{}, fmt.Errorf("could not hand the code to the CLI's login server: %w", err)
		}
	} else {
		// Paste-code flow: the code is typed into the CLI's prompt, in the
		// "<code>#<state>" shape it splits on.
		typed := pasteCode(code, f.authState)
		f.tail.hide(typed)
		// A paste with no "#" is one the CLI will certainly refuse: it does
		// `let [code, state] = pasted.split("#")` and rejects when either half is
		// missing. kunai normally supplies the state it scraped, so this only
		// happens when that scrape came back without one -- and then submitting it
		// anyway bought a rejection, a re-prompt, and ninety seconds of silence
		// ending in "the login timed out". Say what to do instead.
		if !strings.Contains(typed, "#") {
			m.mu.Lock()
			m.flows[id] = f // still live; the user can paste again without restarting
			m.mu.Unlock()
			return CLIProfile{}, fmt.Errorf(
				"that code has no state on it, and the CLI needs both halves. " +
					"Copy the whole value after \"code=\" from the page's address bar, " +
					"including the part after the #")
		}
		if _, err := f.tty.Write([]byte(typed + "\n")); err != nil {
			return CLIProfile{}, fmt.Errorf("could not submit the code: %w", err)
		}
	}

	// Wait for the CLI to exit, but watch what it says meanwhile: a refused code
	// does not end the process, it prints why and prompts again. Reporting the
	// refusal as it happens is the difference between a sentence you can act on
	// and a minute and a half of nothing.
	if err := f.awaitDoneOrRejection(loginDoneTimeout); err != nil {
		_ = f.cmd.Process.Kill()
		m.forget(id)
		return CLIProfile{}, err
	}
	m.forget(id)
	return f.outcome()
}

// awaitDoneOrRejection waits for the login to finalize, and gives up early if the
// CLI says it will not accept what was submitted. Returns nil when the flow
// finished (however it finished), or the reason it cannot.
func (f *loginFlow) awaitDoneOrRejection(timeout time.Duration) error {
	from := f.tail.size()
	deadline := time.Now().Add(timeout)
	for {
		if f.awaitDone(400 * time.Millisecond) {
			return nil
		}
		if why := f.tail.rejected(from); why != "" {
			return errors.New(strings.ToLower(why[:1]) + why[1:])
		}
		if time.Now().After(deadline) {
			return withTail("the login timed out", f.tail)
		}
	}
}

// poll reports whether a login has completed on its own (the browser hit the
// CLI's localhost callback directly), so the client can stop waiting on a paste
// that will never come. It reads the shared outcome the watcher records; the
// account is already registered by finalize.
func (m *loginManager) poll(id string) (done bool, prof CLIProfile, err error) {
	m.mu.Lock()
	f := m.flows[id]
	m.mu.Unlock()
	if f == nil {
		return false, CLIProfile{}, nil // unknown, or already consumed
	}
	f.fmu.Lock()
	done, prof, err = f.finished, f.profile, f.ferr
	f.fmu.Unlock()
	if done {
		m.forget(id)
	}
	return done, prof, err
}

// forget drops a finished flow from the live map. The watcher has already closed
// the PTY, so this only releases the handle.
func (m *loginManager) forget(id string) {
	m.mu.Lock()
	delete(m.flows, id)
	m.mu.Unlock()
}

// cancel kills an abandoned flow.
func (m *loginManager) cancel(id string) {
	m.mu.Lock()
	f := m.flows[id]
	delete(m.flows, id)
	m.mu.Unlock()
	if f != nil {
		_ = f.cmd.Process.Kill()
		_ = f.tty.Close()
	}
}

// sweep kills flows the user abandoned past the TTL, so a walked-away login never
// leaves a stuck subprocess.
func (m *loginManager) sweep() {
	m.mu.Lock()
	defer m.mu.Unlock()
	for id, f := range m.flows {
		if time.Since(f.started) > loginFlowTTL {
			_ = f.cmd.Process.Kill()
			_ = f.tty.Close()
			delete(m.flows, id)
		}
	}
}

// readOAuthURL reads the PTY until the CLI prints its authorize URL or the timeout
// hits, whichever comes first, and returns the LAST one it printed.
//
// The last, not the first, and that distinction was a real bug. The CLI may print
// a loopback authorize URL, fail to open a browser, and then start an entirely
// separate paste-code flow with a fresh state and code_challenge. Both URLs reach
// the PTY seconds apart. Handing out the first one sends the account owner to a
// flow the CLI has abandoned: they sign in, get a perfectly good code, and the
// token exchange rejects it as belonging to a different request. So once a URL
// appears we keep reading for loginURLSettle to see whether another supersedes it.
func readOAuthURL(tty *os.File, tail *ptyTail, timeout time.Duration) (string, error) {
	found := make(chan string, 4)
	failed := make(chan error, 1)
	go func() {
		var buf bytes.Buffer
		chunk := make([]byte, 4096)
		last := ""
		for {
			n, err := tty.Read(chunk)
			if n > 0 {
				buf.Write(chunk[:n])
				_, _ = tail.Write(chunk[:n]) // capture for a hang report
				// Take the newest match, and accept it only once a byte follows it
				// (loc[1] < len), which means the URL terminated at an escape or a
				// space and was not cut off by a mid-read buffer boundary.
				if locs := oauthURL.FindAllIndex(buf.Bytes(), -1); len(locs) > 0 {
					loc := locs[len(locs)-1]
					if loc[1] < buf.Len() {
						if u := string(buf.Bytes()[loc[0]:loc[1]]); u != last {
							last = u
							found <- u
						}
					}
				}
			}
			if err != nil {
				failed <- fmt.Errorf("the login exited before showing a link")
				return
			}
		}
	}()

	var best string
	var settled <-chan time.Time
	deadline := time.After(timeout)
	for {
		select {
		case u := <-found:
			// Each new URL restarts the window, so a third would be caught too.
			best, settled = u, time.After(loginURLSettle)
		case <-settled:
			return best, nil
		case err := <-failed:
			// The CLI died. A URL it printed on the way out is worthless, because
			// there is no process left to hand a code to.
			return "", err
		case <-deadline:
			if best != "" {
				return best, nil // still printing, but we have something usable
			}
			return "", fmt.Errorf("the login didn't produce a link in time")
		}
	}
}

// drain reads a reader to EOF, discarding the bytes. Used to unblock the PTY.
func drain(r *os.File) (int64, error) {
	var total int64
	b := make([]byte, 4096)
	for {
		n, err := r.Read(b)
		total += int64(n)
		if err != nil {
			return total, err
		}
	}
}

// ptyTail captures the tail of a login subprocess's terminal output, so a hang
// or a failure can report what the CLI was actually doing instead of a generic
// "the login timed out". Discarding that output was the real bug in diagnosing a
// stuck login: the CLI usually says what is wrong, and we were deleting it.
//
// It is bounded and redacted, because the login carries an OAuth code and can
// echo credential material, none of which may reach a log or a toast. Even an
// EMPTY tail is a finding: a login that hangs having printed nothing is blocked
// on something out of band (a macOS Keychain unlock dialog a headless launchd
// process can never answer), which no text error would ever show.
type ptyTail struct {
	mu      sync.Mutex
	buf     []byte
	secrets []string // literals to strip (the pasted code)
}

const ptyTailMax = 4096 // keep only the last few KB; the tail is what matters

func (t *ptyTail) Write(p []byte) (int, error) {
	t.mu.Lock()
	t.buf = append(t.buf, p...)
	if len(t.buf) > ptyTailMax {
		t.buf = t.buf[len(t.buf)-ptyTailMax:]
	}
	t.mu.Unlock()
	return len(p), nil
}

// rejected reports the CLI's own complaint about a submitted code, if it has
// made one since `since` bytes of output.
//
// The CLI does not exit when it dislikes a code: it prints why and prompts
// again. finish waited only for the process to end, so a rejection turned into
// ninety seconds of nothing followed by "the login timed out", with the real
// sentence buried at the end of a wall of redacted URL. The answer was on screen
// the whole time.
func (t *ptyTail) rejected(since int) string {
	t.mu.Lock()
	raw := t.buf
	if since < len(raw) {
		raw = raw[since:]
	} else {
		raw = nil
	}
	s := string(raw)
	t.mu.Unlock()
	s = ansiSeq.ReplaceAllString(s, "")
	if m := loginRejection.FindString(s); m != "" {
		return strings.TrimSpace(m)
	}
	return ""
}

// size is how much output has been captured, so a caller can look only at what
// arrives after the moment it acted.
func (t *ptyTail) size() int {
	t.mu.Lock()
	defer t.mu.Unlock()
	return len(t.buf)
}

// loginRejection matches the CLI saying it will not accept what was submitted.
// Both phrasings were measured against claude 2.1.220: a code with no "#state"
// half draws "Invalid code. Please make sure the full code was copied", and a
// well-formed code that fails the token exchange draws "Login failed: ...".
var loginRejection = regexp.MustCompile(`(?i)(Invalid code\.[^\r\n]*|Login failed:[^\r\n]*)`)

// hide registers a literal to strip from the captured text: the pasted code, so
// it never survives into a log even though it was typed into the PTY.
func (t *ptyTail) hide(s string) {
	if s = strings.TrimSpace(s); len(s) >= 6 {
		t.mu.Lock()
		t.secrets = append(t.secrets, s)
		t.mu.Unlock()
	}
}

var (
	ansiSeq  = regexp.MustCompile(`\x1b\[[0-9;?]*[ -/]*[@-~]`)
	tokenish = regexp.MustCompile(`[A-Za-z0-9_\-]{24,}`) // strip anything token-shaped
)

// text renders the captured tail as printable, redacted, single-spaced prose
// fit for a log line or a toast. Empty means the CLI printed nothing capturable.
func (t *ptyTail) text() string {
	t.mu.Lock()
	raw := string(t.buf)
	secrets := append([]string(nil), t.secrets...)
	t.mu.Unlock()

	s := ansiSeq.ReplaceAllString(raw, "")
	s = strings.Map(func(r rune) rune {
		if r == '\n' || r == '\t' || r >= 0x20 {
			return r
		}
		return -1
	}, s)
	for _, sec := range secrets {
		s = strings.ReplaceAll(s, sec, "<code>")
	}
	s = tokenish.ReplaceAllString(s, "<redacted>")

	var lines []string
	for _, ln := range strings.Split(s, "\n") {
		if ln = strings.TrimRight(ln, " \t\r"); ln != "" {
			lines = append(lines, ln)
		}
	}
	out := strings.Join(lines, " | ")
	if len(out) > 600 {
		out = "…" + out[len(out)-600:]
	}
	return out
}

// withTail folds the captured CLI output into an error, so the failure carries
// what the CLI said rather than only that it failed. A silent tail is reported
// as such, because "hung having printed nothing" is itself the diagnosis.
func withTail(msg string, t *ptyTail) error {
	tail := t.text()
	log.Printf("account login: %s; cli output: %s", msg, tailForLog(tail))
	if tail == "" {
		return fmt.Errorf("%s. The CLI printed nothing before it stalled, which usually means it is waiting on a system prompt (on macOS, a Keychain unlock) that a background service cannot answer.", msg)
	}
	return fmt.Errorf("%s. The CLI last said: %s", msg, tail)
}

func tailForLog(tail string) string {
	if tail == "" {
		return "(none)"
	}
	return tail
}

// authStatusCache memoises signed-in checks briefly. Each check shells the CLI
// (~1s) and the Accounts screen asks for every account every time it opens, so a
// short TTL makes reopening instant instead of paying the spawn again. The
// pre-switch guard deliberately does NOT read this cache: a switch is rare and
// deliberate, and there the fresh answer is worth the second.
var authStatusCache = struct {
	mu sync.Mutex
	m  map[string]authStatusEntry
}{m: map[string]authStatusEntry{}}

type authStatusEntry struct {
	ok bool
	at time.Time
}

const authStatusTTL = 30 * time.Second

// authOKCached is authOK behind the TTL cache, for listing only.
func authOKCached(profile CLIProfile) bool {
	profileJSON, _ := json.Marshal(profile)
	key := string(profileJSON)
	authStatusCache.mu.Lock()
	e, hit := authStatusCache.m[key]
	authStatusCache.mu.Unlock()
	if hit && time.Since(e.at) < authStatusTTL {
		return e.ok
	}
	ok, _ := profileAuthStatus(profile)
	authStatusCache.mu.Lock()
	authStatusCache.m[key] = authStatusEntry{ok: ok, at: time.Now()}
	authStatusCache.mu.Unlock()
	return ok
}

// forgetAuthStatus drops the cache after anything that changes who is signed in,
// so a fresh login or a removal shows up at once rather than after the TTL.
func forgetAuthStatus() {
	authStatusCache.mu.Lock()
	clear(authStatusCache.m)
	authStatusCache.mu.Unlock()
}

// authStatus reports whether the account in dir is signed in, via
// `auth status --json`, plus the reason when it is not. An empty dir means the
// default account (~/.claude): leave CLAUDE_CONFIG_DIR unset rather than
// blanking it, which the CLI would not read as "default".
func authStatus(bin, dir string) (bool, string) {
	return profileAuthStatus(CLIProfile{Bin: bin, Dir: dir})
}

// Remove any inherited account directory before applying the selected profile.
// An empty configDir means the default account, not the server's parent login.
func accountAuthEnv(profile CLIProfile) []string {
	env := make(map[string]string)
	for _, entry := range os.Environ() {
		key, value, _ := strings.Cut(entry, "=")
		if key != "CLAUDE_CONFIG_DIR" {
			env[key] = value
		}
	}
	for key, value := range profile.effectiveEnv() {
		env[key] = value
	}
	if profile.configDir() == "" {
		delete(env, "CLAUDE_CONFIG_DIR")
	}
	return envSlice(env)
}

func profileAuthStatus(profile CLIProfile) (bool, string) {
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, profile.Bin, "auth", "status", "--json")
	cmd.Env = accountAuthEnv(profile)
	var errb bytes.Buffer
	cmd.Stderr = &errb
	out, err := cmd.Output()
	if err != nil {
		// The reason matters and used to be thrown away: on macOS the login lives
		// in the Keychain (the CLI namespaces the entry per config dir), so a
		// refused or locked Keychain fails here and the user only saw "that code
		// didn't complete the login". Surface what the CLI actually said.
		if d := strings.TrimSpace(errb.String()); d != "" {
			return false, firstLine(d)
		}
		return false, err.Error()
	}
	var st struct {
		LoggedIn      bool   `json:"loggedIn"`
		Authenticated bool   `json:"authenticated"`
		Status        string `json:"status"`
		Error         string `json:"error"`
	}
	if json.Unmarshal(out, &st) != nil {
		return false, "could not read the CLI's auth status output"
	}
	if st.LoggedIn || st.Authenticated ||
		strings.EqualFold(st.Status, "authenticated") || strings.EqualFold(st.Status, "logged_in") {
		return true, ""
	}
	switch {
	case st.Error != "":
		return false, st.Error
	case st.Status != "":
		return false, "the CLI reports status " + st.Status
	}
	return false, "the CLI reports the account is not signed in"
}

// firstLine trims a multi-line CLI complaint down to something a toast can show.
func firstLine(s string) string {
	if i := strings.IndexByte(s, '\n'); i >= 0 {
		return strings.TrimSpace(s[:i])
	}
	return s
}

// authOK is authStatus without the reason, for callers that only branch on it.
func authOK(bin, dir string) bool {
	ok, _ := authStatus(bin, dir)
	return ok
}

// --- HTTP ---

func (s *Server) handleAccountLoginStart(w http.ResponseWriter, r *http.Request) {
	if s.login == nil {
		writeErr(w, http.StatusServiceUnavailable, "account login unavailable")
		return
	}
	var req struct {
		Name   string `json:"name"`
		Reauth bool   `json:"reauth"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		writeErr(w, http.StatusBadRequest, "invalid body")
		return
	}
	req.Name = strings.TrimSpace(req.Name)
	var id, url string
	var err error
	if req.Reauth {
		// Match accounts only: a provider's authentication lives in Providers.
		var target *CLIProfile
		for _, c := range s.cliList() {
			if strings.EqualFold(c.Name, req.Name) {
				target = &c
				break
			}
		}
		if target == nil {
			writeErr(w, http.StatusNotFound, "account not found; reload Accounts and try again")
			return
		}
		if isProxyProfile(*target) {
			writeErr(w, http.StatusBadRequest, "this account uses a proxy; update its connection credentials instead")
			return
		}
		id, url, _, err = s.login.startProfile(r.Context(), *target, true)
	} else if s.accountNameTaken(req.Name) {
		writeErr(w, http.StatusConflict, "an account with that name already exists")
		return
	} else {
		id, url, _, err = s.login.start(r.Context(), req.Name)
	}
	if err != nil {
		writeErr(w, http.StatusBadRequest, err.Error())
		return
	}
	writeJSON(w, http.StatusOK, map[string]string{"login_id": id, "url": url})
}

func (s *Server) handleAccountLoginFinish(w http.ResponseWriter, r *http.Request) {
	if s.login == nil {
		writeErr(w, http.StatusServiceUnavailable, "account login unavailable")
		return
	}
	var req struct {
		LoginID string `json:"login_id"`
		Code    string `json:"code"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil || strings.TrimSpace(req.Code) == "" {
		writeErr(w, http.StatusBadRequest, "paste the code from the browser")
		return
	}
	profile, err := s.login.finish(req.LoginID, req.Code)
	if err != nil {
		writeErr(w, http.StatusBadRequest, err.Error())
		return
	}
	// The account is already registered by the login's finalize; just report it.
	writeJSON(w, http.StatusOK, map[string]string{"name": profile.Name})
}

// handleAccountLoginStatus reports whether a login finished on its own — the
// browser hit the CLI's localhost callback directly, so no code was ever pasted.
// The client polls this after opening the sign-in page and closes the dialog
// when it returns done, so the local-browser case completes without a manual
// step.
func (s *Server) handleAccountLoginStatus(w http.ResponseWriter, r *http.Request) {
	if s.login == nil {
		writeErr(w, http.StatusServiceUnavailable, "account login unavailable")
		return
	}
	var req struct {
		LoginID string `json:"login_id"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		writeErr(w, http.StatusBadRequest, "invalid body")
		return
	}
	done, profile, err := s.login.poll(req.LoginID)
	if done && err != nil {
		writeErr(w, http.StatusBadRequest, err.Error())
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{"done": done, "name": profile.Name})
}

func (s *Server) handleAccountLoginCancel(w http.ResponseWriter, r *http.Request) {
	if s.login != nil {
		var req struct {
			LoginID string `json:"login_id"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)
		s.login.cancel(req.LoginID)
	}
	w.WriteHeader(http.StatusNoContent)
}

func (s *Server) accountNameTaken(name string) bool {
	name = strings.TrimSpace(name)
	for _, c := range s.cliList() {
		if strings.EqualFold(c.Name, name) {
			return true
		}
	}
	return false
}

// AccountInfo is one account for the Accounts screen: its name, whether it is the
// default, and whether it is currently signed in.
type AccountInfo struct {
	Name    string `json:"name"`
	Default bool   `json:"default"`
	Ready   bool   `json:"ready"`
}

// handleAccounts lists the machine's accounts with their signed-in status, for the
// Accounts screen. Each status is a live `auth status` shell (~1s), so they run
// concurrently: the whole list resolves in about one check, not one per account.
func (s *Server) handleAccounts(w http.ResponseWriter, r *http.Request) {
	list := s.cliList()
	out := make([]AccountInfo, len(list))
	var wg sync.WaitGroup
	for i, c := range list {
		out[i] = AccountInfo{Name: c.Name, Default: i == 0}
		wg.Add(1)
		go func(i int, c CLIProfile) {
			defer wg.Done()
			out[i].Ready = authOKCached(c) // distinct index: no shared write
		}(i, c)
	}
	wg.Wait()
	writeJSON(w, http.StatusOK, out)
}

// handleAccountRemove drops an account from the list. The default account can't be
// removed (a machine always needs one runnable Claude). The account's config dir
// is left on disk, so its transcripts and login survive a re-add.
func (s *Server) handleAccountRemove(w http.ResponseWriter, r *http.Request) {
	name := r.PathValue("name")
	list := s.cliList()
	if len(list) > 0 && strings.EqualFold(list[0].Name, name) {
		writeErr(w, http.StatusBadRequest, "the default account can't be removed")
		return
	}
	kept := make([]CLIProfile, 0, len(list))
	for _, c := range list {
		if !strings.EqualFold(c.Name, name) {
			kept = append(kept, c)
		}
	}
	forgetAuthStatus()
	writeJSON(w, http.StatusOK, s.saveCLIs(kept))
}

// handleSetAccount switches a live session to a different account, keeping its
// conversation. Claude ties a conversation's memory to the account's config dir,
// so the transcript is copied into the target account's projects folder first,
// then the session is respawned under that account with --resume. The resumed
// process authenticates and bills as the new account; its first turn re-reads the
// whole context uncached (the accepted cost of the switch). The id is unchanged.
func (s *Server) handleSetAccount(w http.ResponseWriter, r *http.Request) {
	id := r.PathValue("id")
	sess, ok := s.mgr.Get(id)
	if !ok {
		writeErr(w, http.StatusNotFound, "session not found")
		return
	}
	var req struct {
		Name string `json:"name"`
		// Model is what to run once there, for a client whose model menu lists
		// every provider's models: picking one in another provider's group is a
		// move AND a model, and as two requests the second raced the first
		// respawn's hello and lost. A provider model is pinned onto the provider
		// (as /provider-model does); a Claude tier becomes the spawn model.
		Model string `json:"model"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		writeErr(w, http.StatusBadRequest, "invalid body")
		return
	}
	req.Model = strings.TrimSpace(req.Model)
	if p := s.providerNamed(req.Name); p != nil && req.Model != "" && !strings.EqualFold(p.Name, sess.Meta().CLI) {
		s.pinProviderModel(p, req.Model)
	}
	// Resolved strictly: the name IS the request here, so an unknown one has to
	// say so. resolveCLI would hand back the default account, which then compares
	// equal to a session already on the default and answers "already on it" —
	// success, with nothing done. See lookupCLI.
	target, known := s.lookupCLI(req.Name)
	if !known {
		writeErr(w, http.StatusNotFound,
			"There is no account or provider called "+req.Name+" on this machine any more. Reload and pick again.")
		return
	}
	if s.isProviderName(req.Name) {
		s.ensureCLIProxyReady(req.Name) // only if THIS provider needs the sidecar
	}
	if strings.EqualFold(target.Name, sess.Meta().CLI) {
		writeJSON(w, http.StatusOK, sess.Meta()) // already on it
		return
	}
	// Pre-flight: confirm the target account is actually signed in before touching
	// the live session. The restart below closes the running process first, so a
	// switch to a signed-out account would drop the session (the conversation
	// survives on disk, but the live tab would not) and only fail afterwards, since
	// the respawn is async. Checking here refuses cleanly and leaves the current
	// session running untouched. This shells `auth status` once (~1s), the price of
	// a deliberate switch, not a per-turn cost.
	// A proxy provider has no OAuth login in a config dir -- the token in its env
	// is the whole auth -- so the sign-in preflight does not apply to it.
	if !isProxyProfile(target) && !authOK(target.Bin, target.configDir()) {
		writeErr(w, http.StatusConflict, "The "+target.Name+" account is signed out. Choose Sign in again next to it in Settings → Accounts, then retry.")
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 45*time.Second)
	defer cancel()
	spawn := ""
	if !isProxyProfile(target) && isClaudeTierModel(req.Model) {
		spawn = req.Model
	}
	restarted, err := s.switchSessionToAccountModel(ctx, sess, target, spawn)
	if err != nil {
		writeErr(w, http.StatusBadRequest, err.Error())
		return
	}
	writeJSON(w, http.StatusOK, restarted.Meta())
}

// switchSessionToAccount moves a live session onto target, keeping its id and
// conversation: the transcript is copied into target's config dir so the resumed
// process loads the full context under the new login, then the session is
// respawned under that account. Shared by the manual account switch
// (handleSetAccount) and auto-failover (failover.go). Callers are responsible for
// any sign-in/provider-readiness preflight; this performs the move and respawn.
func (s *Server) switchSessionToAccount(ctx context.Context, sess *session.Session, target CLIProfile) (*session.Session, error) {
	return s.switchSessionToAccountModel(ctx, sess, target, "")
}

// switchSessionToAccountModel is switchSessionToAccount with the Claude model to
// spawn under; "" keeps the usual rule (carry the model over, or reset a
// provider model to the default tier).
func (s *Server) switchSessionToAccountModel(ctx context.Context, sess *session.Session, target CLIProfile, spawnModel string) (*session.Session, error) {
	id := sess.Meta().ID
	// cid is the CLI-assigned id once a turn has happened; before that the
	// transcript (if any) lives under the handle id.
	cid := sess.ClaudeSessionID()
	if cid == "" {
		cid = id
	}
	cur := s.resolveCLI(sess.Meta().CLI)
	if _, err := stageTranscriptForSwitch(cur.configDir(), target.configDir(), cid, func() string {
		return s.transcriptForID(cid)
	}); err != nil {
		return nil, fmt.Errorf("could not move the conversation to that account: %w", err)
	}
	// Reset the model when the target account can't use the current one (a provider
	// model carried into a Claude account), so the picker shows a real tier and the
	// CLI spawns with a slot it understands.
	model := s.switchModelFor(target, sess.Meta().Model)
	if spawnModel != "" {
		model = spawnModel
	}
	restarted, err := s.mgr.RestartWithAccountModel(ctx, id, target.Name, target.Bin, target.effectiveEnv(), model, loadTranscriptTurns)
	if err != nil {
		return nil, err
	}
	s.armSession(restarted)
	return restarted, nil
}

// copyFile copies src to dst, creating dst's parent folder. Used to move a
// stageTranscriptForSwitch puts cid's transcript in the target account's projects
// folder so the resumed process loads the whole conversation under the new login.
//
// The source MUST come from the account the session is running on now (curDir).
// Resolving it with a cross-account scan instead was a data-loss bug: that scan
// walks the default account first, so switching away from a non-default account
// picked the default's own stale (or empty) copy as the "source" and wrote it
// over the target, and when the two resolved to the same path the copy truncated
// the real transcript to nothing. srcFallback is the cross-account lookup, used
// only when the current account has no copy (an id assigned but not yet flushed
// there). Returns the destination written, or "" when there was nothing to copy.
func stageTranscriptForSwitch(curDir, targetDir, cid string, srcFallback func() string) (string, error) {
	src := transcriptPath(curDir, cid)
	if src == "" && srcFallback != nil {
		src = srcFallback()
	}
	if src == "" {
		return "", nil
	}
	// The project-slug folder is derived from the cwd, so mirroring the source's
	// folder name puts the copy where the target's CLI will look for it.
	dst := filepath.Join(claudeRoot(targetDir), filepath.Base(filepath.Dir(src)), cid+".jsonl")
	if err := copyFile(src, dst); err != nil {
		return "", err
	}
	return dst, nil
}

// session's transcript into another account's config dir on an account switch.
func copyFile(src, dst string) error {
	in, err := os.Open(src)
	if err != nil {
		return err
	}
	defer in.Close()
	// Never copy a file onto itself: os.Create truncates the destination first, so
	// a self-copy would zero the source before reading it and destroy the
	// transcript. When src and dst are the same file the content is already in
	// place, so there is nothing to do. (This was a real data-loss bug: a switch
	// whose source lookup resolved to the target account's own copy wiped it.)
	si, siErr := in.Stat()
	if siErr == nil {
		if di, err := os.Stat(dst); err == nil && os.SameFile(si, di) {
			return nil
		}
	}
	if err := os.MkdirAll(filepath.Dir(dst), 0o700); err != nil {
		return err
	}
	// Stage into a temp file and rename it in, so an interrupted copy of a large
	// transcript never leaves a truncated file the resume would load as empty.
	tmp := dst + ".tmp"
	// A stale temp from a killed run would block the clone, which needs to create
	// its destination.
	os.Remove(tmp)

	// Prefer a copy-on-write clone: where the filesystem supports it (btrfs, XFS
	// with reflink, and APFS on every modern Mac) an 80MB transcript is staged
	// instantly and costs no extra disk until one side diverges, and the clone is
	// a separate inode so the two accounts stay independent exactly as a byte copy
	// would leave them. ext4 refuses, and then we copy in 1MB chunks rather than
	// io.Copy's 32KB default: same bytes, ~30x fewer syscalls.
	if err := cloneFile(src, tmp); err != nil {
		out, err := os.Create(tmp)
		if err != nil {
			return err
		}
		if _, err := io.CopyBuffer(out, in, make([]byte, 1<<20)); err != nil {
			out.Close()
			os.Remove(tmp)
			return err
		}
		if err := out.Close(); err != nil {
			os.Remove(tmp)
			return err
		}
	}
	// Whichever path ran, refuse to publish a short file. The failure that cost a
	// real conversation was a transcript arriving truncated, so the staged copy
	// must be at least as long as the source was when we opened it (a live
	// transcript may have grown meanwhile, which is fine; shrinking never is).
	fi, err := os.Stat(tmp)
	if err != nil {
		os.Remove(tmp)
		return err
	}
	if siErr == nil && fi.Size() < si.Size() {
		os.Remove(tmp)
		return fmt.Errorf("staged transcript is short: got %d bytes, source had %d", fi.Size(), si.Size())
	}
	return os.Rename(tmp, dst)
}

// loginSweepLoop kills abandoned login flows on an interval.
func (s *Server) loginSweepLoop(ctx context.Context) {
	if s.login == nil {
		return
	}
	t := time.NewTicker(time.Minute)
	defer t.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-t.C:
			s.login.sweep()
		}
	}
}
