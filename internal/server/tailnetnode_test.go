package server

import (
	"context"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"strconv"
	"strings"
	"testing"

	"github.com/hegade/kunai/internal/preview"
	"github.com/hegade/kunai/internal/tailnode"
)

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
	if code := req(s.tailnetHandler()); code != http.StatusOK {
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
