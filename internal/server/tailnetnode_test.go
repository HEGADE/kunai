package server

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"strconv"
	"strings"
	"sync/atomic"
	"syscall"
	"testing"
	"time"

	"github.com/hegade/kunai/internal/preview"
	"github.com/hegade/kunai/internal/tailnode"
	"tailscale.com/client/tailscale/apitype"
	"tailscale.com/ipn/ipnstate"
)

// The machine's Tailscale address can vanish (Tailscale off, uninstalled, not
// up yet at boot). kunai used to exit and crash-loop, taking its own tailnet
// device down with it. Now a missing address is waited out and picked back up,
// while any other bind failure still stops kunai, because retrying cannot fix
// a port somebody else holds.
func TestAMissingAddressIsWaitedOutAndOtherBindErrorsAreNot(t *testing.T) {
	was := mainRetry
	mainRetry = time.Millisecond
	defer func() { mainRetry = was }()
	s := &Server{cfg: Config{Addr: "100.64.0.9:8443"}}

	// Missing twice, then the address is back and the server runs until shutdown.
	tries := 0
	err := s.keepServing(context.Background(), func() error {
		tries++
		if tries <= 2 {
			return &net.OpError{Op: "listen", Net: "tcp", Err: syscall.EADDRNOTAVAIL}
		}
		return http.ErrServerClosed
	})
	if tries != 3 {
		t.Errorf("tried %d times, want it to keep trying until the address came back", tries)
	}
	if err != http.ErrServerClosed {
		t.Errorf("err = %v, want the ordinary shutdown once it was serving", err)
	}

	// A port in use is not something waiting fixes.
	calls := 0
	err = s.keepServing(context.Background(), func() error {
		calls++
		return &net.OpError{Op: "listen", Net: "tcp", Err: syscall.EADDRINUSE}
	})
	if calls != 1 || err == nil {
		t.Errorf("port in use: %d tries, err %v, want one try and the error returned", calls, err)
	}

	// Shutting down while waiting is a clean exit, not a crash.
	ctx, cancel := context.WithCancel(context.Background())
	mainRetry = time.Hour
	done := make(chan error, 1)
	go func() {
		done <- s.keepServing(ctx, func() error {
			return &net.OpError{Op: "listen", Net: "tcp", Err: syscall.EADDRNOTAVAIL}
		})
	}()
	time.Sleep(20 * time.Millisecond)
	cancel()
	select {
	case err := <-done:
		if err != nil {
			t.Errorf("shutdown while waiting returned %v, want nil", err)
		}
	case <-time.After(2 * time.Second):
		t.Error("shutdown did not end the wait")
	}
}

// fakeNode stands in for a real one, so turning the switch on in a test does
// not join a real tailnet.
type fakeNode struct {
	started, closed atomic.Bool
	served          chan struct{}
}

func (f *fakeNode) Start(context.Context) error { f.started.Store(true); return nil }
func (f *fakeNode) Adopt(string)                {}
func (f *fakeNode) Serve(ctx context.Context, h http.Handler) {
	close(f.served)
	<-ctx.Done()
}
func (f *fakeNode) Status() tailnode.Status {
	return tailnode.Status{Enabled: true, Hostname: "kunai-test", State: tailnode.NeedsLogin, AuthURL: "https://login.example/a/1"}
}
func (f *fakeNode) Close() error     { f.closed.Store(true); return nil }
func (f *fakeNode) SetTags([]string) {}
func (f *fakeNode) WhoIs(context.Context, string) (*apitype.WhoIsResponse, error) {
	return nil, errors.New("fake node: nobody")
}
func (f *fakeNode) SelfStatus(context.Context) (*ipnstate.Status, error) {
	return nil, errors.New("fake node: not signed in")
}

func flip(t *testing.T, s *Server, on bool) tailnode.Status {
	t.Helper()
	body := `{"enabled":false}`
	if on {
		body = `{"enabled":true}`
	}
	w := httptest.NewRecorder()
	s.handleSetTailnetNode(w, httptest.NewRequest("POST", "/api/tailnet-node", strings.NewReader(body)))
	if w.Code != http.StatusOK {
		t.Fatalf("switch answered %d: %s", w.Code, w.Body.String())
	}
	var st tailnode.Status
	if err := json.Unmarshal(w.Body.Bytes(), &st); err != nil {
		t.Fatal(err)
	}
	return st
}

// The panel used to tell you to edit a service file. Now the switch starts the
// node at once, with no restart, serves the app on it, remembers the choice
// for the next start, and turning it off stops it.
func TestTheSwitchStartsAndStopsTheNodeWithoutARestart(t *testing.T) {
	dir := t.TempDir()
	fake := &fakeNode{served: make(chan struct{})}
	was := newLateNode
	newLateNode = func(string, string) lateNode { return fake }
	defer func() { newLateNode = was }()

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	s := &Server{cfg: Config{DataDir: dir}, baseCtx: ctx}

	st := flip(t, s, true)
	if !fake.started.Load() {
		t.Fatal("the switch did not start a node")
	}
	select {
	case <-fake.served:
	case <-time.After(2 * time.Second):
		t.Fatal("the node was started but the app was never served on it")
	}
	if !st.Enabled || st.AuthURL == "" {
		t.Errorf("status = %+v, want it on and offering the sign-in link", st)
	}
	if !tailnode.Wanted(dir) {
		t.Error("the choice was not remembered for the next start")
	}

	// Pressing it twice must not start a second node on the same identity.
	fake2 := &fakeNode{served: make(chan struct{})}
	newLateNode = func(string, string) lateNode { return fake2 }
	flip(t, s, true)
	if fake2.started.Load() {
		t.Error("a second press started a second node")
	}

	st = flip(t, s, false)
	if !fake.closed.Load() || st.Enabled {
		t.Errorf("off: closed=%v status=%+v, want the node stopped and reported off", fake.closed.Load(), st)
	}
	if tailnode.Wanted(dir) {
		t.Error("turned off, yet the next start would bring it back")
	}
}

// Turning off the node kunai BOOTED with stops it, but push and previews still
// name its address until a restart, so the card has to say one is needed.
func TestTurningOffTheBootNodeAsksForARestart(t *testing.T) {
	s := &Server{cfg: Config{DataDir: t.TempDir()}, node: tailnode.New(t.TempDir(), "kunai-test")}
	st := flip(t, s, false)
	if st.Enabled || !st.RestartNeeded {
		t.Errorf("status = %+v, want off with a restart needed to finish", st)
	}
}

// The restart button exits for the service manager to bring kunai back, the
// same way self-update does, and answers before it goes.
func TestRestartAnswersThenExits(t *testing.T) {
	exited := make(chan struct{})
	was := exitForRestart
	exitForRestart = func() { close(exited) }
	defer func() { exitForRestart = was }()

	w := httptest.NewRecorder()
	(&Server{}).handleRestart(w, httptest.NewRequest("POST", "/api/restart", nil))
	if w.Code != http.StatusAccepted {
		t.Fatalf("answered %d, want 202 before exiting", w.Code)
	}
	select {
	case <-exited:
	case <-time.After(3 * time.Second):
		t.Fatal("never exited")
	}
}

// A node install binds loopback for its main listener, and the loopback guard
// refuses anything not addressed to a loopback name. Serving the node with that
// handler would have answered every request from the phone with "kunai is
// running in local mode" -- the node up, signed in and certified, and unusable.
// So the node gets the tailnet's perimeter, and this pins both halves.
func TestTheNodeIsServedWithTheTailnetsPerimeter(t *testing.T) {
	s := &Server{cfg: Config{Addr: "127.0.0.1:8443"}}
	req := func(h http.Handler) int {
		r := httptest.NewRequest("GET", "/api/tailnet-node", nil)
		r.Host = "kunai-mac.tail1234.ts.net"
		r.Header.Set("Origin", "https://kunai-mac.tail1234.ts.net")
		w := httptest.NewRecorder()
		h.ServeHTTP(w, r)
		return w.Code
	}
	if code := req(s.Handler()); code != http.StatusForbidden {
		t.Fatalf("loopback main listener answered %d to the node's name; the premise of this test is gone", code)
	}
	owner := ownerTailnet()
	if code := req(s.tailnetHandler(func() tailnetSource { return owner })); code != http.StatusOK {
		t.Errorf("the node's handler answered %d to a request for the node, want 200", code)
	}
}

// Without a node the endpoint still answers, so the app can tell "not turned
// on" from "not reachable".
func TestTailnetNodeStatusWhenOff(t *testing.T) {
	s := &Server{}
	w := httptest.NewRecorder()
	s.handleTailnetNode(w, httptest.NewRequest("GET", "/api/tailnet-node", nil))
	if w.Code != http.StatusOK || !strings.Contains(w.Body.String(), `"enabled":false`) {
		t.Errorf("got %d %s", w.Code, w.Body.String())
	}
}

// A forward has to open where the phone can reach it, which on a node install is
// the node's own listener and not a host address. The splice behind it must not
// care which.
func TestAPreviewForwardOpensOnTheSuppliedListener(t *testing.T) {
	dev := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		_, _ = io.WriteString(w, "dev server")
	}))
	defer dev.Close()
	_, p, _ := net.SplitHostPort(strings.TrimPrefix(dev.URL, "http://"))
	port, _ := strconv.Atoi(p)

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	fwd := newPreviewForwarder(ctx, "kunai-test")
	var opened net.Listener
	var askedFor int
	fwd.listen = func(port int) (net.Listener, error) {
		askedFor = port
		ln, err := net.Listen("tcp", "127.0.0.1:0") // stands in for the node
		opened = ln
		return ln, err
	}
	if err := fwd.open("sess-a", port); err != nil {
		t.Fatalf("open: %v", err)
	}
	if askedFor != port || opened == nil {
		t.Fatalf("listener asked for %d, want the preview's own port %d", askedFor, port)
	}
	res, err := http.Get("http://" + opened.Addr().String() + "/")
	if err != nil {
		t.Fatalf("the forwarded listener did not answer: %v", err)
	}
	b, _ := io.ReadAll(res.Body)
	res.Body.Close()
	if string(b) != "dev server" {
		t.Errorf("got %q through the forward", b)
	}
	fwd.close("sess-a", port)
}

// On a node install a dev server bound to 0.0.0.0 is reachable on every address
// except the one the phone uses, so it must be offered for forwarding rather
// than linked as "already reachable".
func TestOnANodeEveryPreviewNeedsForwarding(t *testing.T) {
	s := &Server{node: tailnode.New(t.TempDir(), "kunai-test"), cfg: Config{PublicURL: "https://kunai-test.t.ts.net"}}
	views := s.decorate("sess-a", []preview.Server{{Port: 3000, Command: "node", Local: false}})
	if len(views) != 1 || views[0].URL != "" {
		t.Errorf("decorate = %+v, want no ready-made link: the host's socket is not on the node", views)
	}
}

// The machine's Funnel publishes under the machine's name and every link kunai
// builds names the node, so public links are refused, and refused before the
// gate opens a listener nothing will ever be pointed at.
func TestANodeInstallRefusesPublicLinksCleanly(t *testing.T) {
	s := &Server{node: tailnode.New(t.TempDir(), "kunai-test")}
	if st := s.funnelStatus(0); st.Available || st.Error != nodeFunnelRefusal {
		t.Errorf("funnelStatus = %+v, want unavailable with the reason", st)
	}
	w := httptest.NewRecorder()
	s.handleFunnelOn(w, httptest.NewRequest("POST", "/api/funnel", strings.NewReader(`{"port":443}`)))
	if w.Code != http.StatusConflict {
		t.Errorf("Funnel on answered %d, want 409", w.Code)
	}
}
