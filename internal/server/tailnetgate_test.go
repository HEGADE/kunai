package server

import (
	"context"
	"encoding/json"
	"errors"
	"net"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	"tailscale.com/client/tailscale/apitype"
	"tailscale.com/ipn/ipnstate"
	"tailscale.com/tailcfg"
	"tailscale.com/types/views"
)

// fakeTailnet answers WhoIs from a table, keyed by remote IP.
type fakeTailnet struct {
	selfLogin string   // empty with selfTags set: a tagged node
	selfTags  []string // the node's own tags
	selfIP    string
	who       map[string]*apitype.WhoIsResponse
	whoErr    error
	calls     int
}

func (f *fakeTailnet) WhoIs(_ context.Context, remoteAddr string) (*apitype.WhoIsResponse, error) {
	f.calls++
	if f.whoErr != nil {
		return nil, f.whoErr
	}
	host, _, err := net.SplitHostPort(remoteAddr)
	if err != nil {
		host = remoteAddr
	}
	if res, ok := f.who[host]; ok {
		return res, nil
	}
	return nil, errors.New("no such peer")
}

func (f *fakeTailnet) SelfStatus(context.Context) (*ipnstate.Status, error) {
	ip := netip.MustParseAddr(f.selfIP)
	st := &ipnstate.Status{
		Self: &ipnstate.PeerStatus{UserID: 1, TailscaleIPs: []netip.Addr{ip}},
		User: map[tailcfg.UserID]tailcfg.UserProfile{},
	}
	if len(f.selfTags) > 0 {
		tags := views.SliceOf(f.selfTags)
		st.Self.Tags = &tags
		st.User[1] = tailcfg.UserProfile{LoginName: "tagged-devices"}
	} else {
		st.User[1] = tailcfg.UserProfile{LoginName: f.selfLogin}
	}
	return st, nil
}

func person(login, device string) *apitype.WhoIsResponse {
	return &apitype.WhoIsResponse{
		Node:        &tailcfg.Node{Name: device + ".tail.ts.net.", User: 2},
		UserProfile: &tailcfg.UserProfile{LoginName: login},
	}
}

func taggedDevice(device string, tags ...string) *apitype.WhoIsResponse {
	return &apitype.WhoIsResponse{
		Node: &tailcfg.Node{Name: device + ".tail.ts.net.", Tags: tags},
		// What Tailscale really reports for a tagged node: a placeholder
		// person every tagged device shares. Matching on it would let every
		// tagged device in as each other.
		UserProfile: &tailcfg.UserProfile{LoginName: "tagged-devices"},
	}
}

// The remote addresses the tests send from. 192.0.2.1 is httptest's default.
const (
	ipOwnerPhone = "192.0.2.1"
	ipStranger   = "100.64.0.20"
	ipFriend     = "100.64.0.21"
	ipPeer       = "100.64.0.30"
	ipServer     = "100.64.0.40"
	ipSelf       = "100.64.0.1"
)

func ownerTailnet() *fakeTailnet {
	return &fakeTailnet{
		selfLogin: "owner@example.com",
		selfIP:    ipSelf,
		who: map[string]*apitype.WhoIsResponse{
			ipOwnerPhone: person("Owner@Example.com", "iphone"),
			ipStranger:   person("stranger@example.com", "laptop"),
			ipFriend:     person("friend@example.com", "friend-mac"),
			ipPeer:       taggedDevice("kunai-ec2", "tag:kunai"),
			ipServer:     taggedDevice("build-box", "tag:server"),
		},
	}
}

// gatedServer is a server whose main listener is a tailnet address, with the
// host's tailscaled replaced by src.
func gatedServer(t *testing.T, src tailnetSource) *Server {
	t.Helper()
	s := &Server{cfg: Config{Addr: ipSelf + ":8443", DataDir: t.TempDir()}}
	s.access = loadTailnetAccess(s.cfg.DataDir)
	s.gates.hostT = src
	return s
}

func send(h http.Handler, method, path, from string) *httptest.ResponseRecorder {
	r := httptest.NewRequest(method, path, strings.NewReader("{}"))
	r.RemoteAddr = from + ":41641"
	w := httptest.NewRecorder()
	h.ServeHTTP(w, r)
	return w
}

// The decision table, without any network.
func TestTailnetGateDecisions(t *testing.T) {
	pol := tailnetPolicy{Owners: []string{"owner@example.com"}, Allowed: []string{"friend@example.com"}}
	owner := &tailnetWho{Login: "owner@example.com", Device: "iphone"}
	other := &tailnetWho{Login: "stranger@example.com", Device: "laptop"}
	friend := &tailnetWho{Login: "friend@example.com", Device: "mac"}
	peer := &tailnetWho{Tags: []string{"tag:kunai"}, Device: "kunai-ec2"}
	server := &tailnetWho{Tags: []string{"tag:server"}, Device: "build-box"}
	self := &tailnetWho{Self: true}

	cases := []struct {
		name         string
		who          *tailnetWho
		err          error
		method, path string
		pol          tailnetPolicy
		allow        bool
	}{
		{"owner reaches sessions", owner, nil, "POST", "/api/sessions", pol, true},
		{"owner reaches the socket", owner, nil, "GET", "/ws/app/abc", pol, true},
		{"another person is refused", other, nil, "GET", "/api/sessions", pol, false},
		{"another person is refused even the stats", other, nil, "GET", "/api/stats", pol, false},
		{"an allowed person gets everything", friend, nil, "POST", "/api/sessions", pol, true},
		{"a kunai peer reaches the discovery probe", peer, nil, "GET", "/api/stats", pol, true},
		{"a kunai peer reaches the push relay", peer, nil, "POST", "/api/push/relay", pol, true},
		{"a kunai peer is refused sessions", peer, nil, "GET", "/api/sessions", pol, false},
		{"a kunai peer is refused creating one", peer, nil, "POST", "/api/sessions", pol, false},
		{"a kunai peer is refused the socket", peer, nil, "GET", "/ws/app/abc", pol, false},
		{"a kunai peer is refused the fleet socket", peer, nil, "GET", "/ws/fleet", pol, false},
		{"a kunai peer is refused the app shell", peer, nil, "GET", "/", pol, false},
		{"another tag is refused the stats", server, nil, "GET", "/api/stats", pol, false},
		{"a WhoIs error is refused", nil, errors.New("tailscaled down"), "GET", "/api/stats", pol, false},
		{"no identity at all is refused", nil, nil, "GET", "/", pol, false},
		{"this machine itself is let in", self, nil, "POST", "/api/sessions", pol, true},
		{"unknown owner lets a person in", other, nil, "GET", "/api/sessions", tailnetPolicy{AnyUser: true}, true},
		{"unknown owner still refuses a tag", server, nil, "GET", "/api/sessions", tailnetPolicy{AnyUser: true}, false},
		{"an empty policy refuses a person", other, nil, "GET", "/api/sessions", tailnetPolicy{}, false},
	}
	for _, c := range cases {
		got := decideTailnet(c.who, c.err, c.method, c.path, c.pol) == ""
		if got != c.allow {
			t.Errorf("%s: allowed=%v, want %v", c.name, got, c.allow)
		}
	}
}

// THE pin. A peer is one more device on the tailnet, so everything it can
// reach is reachable by whoever steals its node key. The list is closed by
// default: a route added later is refused to a peer until somebody adds it here
// on purpose, and this test is where that decision has to be made.
func TestTailnetGatePeerRoutesArePinned(t *testing.T) {
	want := map[string]bool{
		"GET /api/stats":        true,
		"POST /api/push/relay":  true,
		"POST /api/power/relay": true,
		"POST /api/power/stop":  true,
	}
	if !reflect.DeepEqual(machineRoutes, want) {
		t.Fatalf("machineRoutes changed to %v; a peer reaching a new route needs a reason recorded here", machineRoutes)
	}

	src := ownerTailnet()
	h := gatedServer(t, src).Handler()
	refused := []struct{ method, path string }{
		{"GET", "/api/sessions"},
		{"POST", "/api/sessions"},
		{"GET", "/api/browse"},
		{"POST", "/api/upload"},
		{"GET", "/api/history"},
		{"GET", "/api/machines"},
		{"POST", "/api/update"},
		{"POST", "/api/restart"},
		{"GET", "/api/tailnet-access"},
		{"POST", "/api/tailnet-access"},
		{"POST", "/api/tailnet-node"},
		{"POST", "/api/funnel"},
		{"POST", "/api/shares"},
		{"POST", "/api/handoff"},
		{"GET", "/api/sessions/abc/file"},
		{"GET", "/ws/app/abc"},
		{"GET", "/ws/fleet"},
		{"GET", "/"},
		{"GET", "/api/some-route-added-next-year"},
	}
	for _, rt := range refused {
		w := send(h, rt.method, rt.path, ipPeer)
		if w.Code != http.StatusForbidden {
			t.Errorf("a tag:kunai peer got %d on %s %s, want 403", w.Code, rt.method, rt.path)
		}
	}
	// And the two it needs get past the gate (the relay answers 404 here only
	// because this test server has no push configured).
	if w := send(h, "POST", "/api/push/relay", ipPeer); w.Code == http.StatusForbidden {
		t.Errorf("a peer was refused the push relay: %s", w.Body)
	}
}

// End to end through the real handler chain, as the main listener serves it.
func TestTailnetGateOnTheMainListener(t *testing.T) {
	src := ownerTailnet()
	s := gatedServer(t, src)
	h := s.Handler()

	if w := send(h, "GET", "/api/tailnet-access", ipOwnerPhone); w.Code != http.StatusOK {
		t.Fatalf("the owner's phone got %d: %s", w.Code, w.Body)
	}
	w := send(h, "GET", "/api/tailnet-access", ipStranger)
	if w.Code != http.StatusForbidden {
		t.Fatalf("another person got %d, want 403", w.Code)
	}
	var body struct {
		Error string `json:"error"`
		Kunai string `json:"kunai"`
	}
	_ = json.Unmarshal(w.Body.Bytes(), &body)
	if body.Kunai != "refused" || !strings.Contains(body.Error, "stranger@example.com") {
		t.Errorf("refusal body %s should name who was refused and carry the kunai marker", w.Body)
	}
	if w.Header().Get("Access-Control-Allow-Origin") != "*" {
		t.Errorf("a refusal should still carry CORS, so the app can read why")
	}
	if w := send(h, "GET", "/ws/app/abc", ipStranger); w.Code != http.StatusForbidden {
		t.Errorf("another person's websocket handshake got %d, want 403", w.Code)
	}
	if w := send(h, "GET", "/api/tailnet-access", ipServer); w.Code != http.StatusForbidden {
		t.Errorf("a tag:server device got %d, want 403", w.Code)
	}
	// Loopback is never gated, even on a listener that is: it is the way back in.
	if w := send(h, "GET", "/api/tailnet-access", "127.0.0.1"); w.Code != http.StatusOK {
		t.Errorf("loopback got %d, want 200", w.Code)
	}
	// This machine's own tailnet address is the machine itself.
	if w := send(h, "GET", "/api/tailnet-access", ipSelf); w.Code != http.StatusOK {
		t.Errorf("this machine's own tailnet address got %d, want 200", w.Code)
	}
	// Adding a person on the allowed list lets them in at once.
	s.access.Set(tailnetAccessConfig{Allowed: []string{"stranger@example.com"}})
	s.forgetTailnetPolicy()
	if w := send(h, "GET", "/api/tailnet-access", ipStranger); w.Code != http.StatusOK {
		t.Errorf("an allowed person got %d, want 200", w.Code)
	}
	// WhoIs is cached per address, not asked per request.
	before := src.calls
	for i := 0; i < 5; i++ {
		send(h, "GET", "/api/tailnet-access", ipOwnerPhone)
	}
	if src.calls != before {
		t.Errorf("WhoIs was asked %d more times for an address it already knew", src.calls-before)
	}
}

// Fail closed: tailscaled not answering is a refusal for everybody on the
// tailnet, and never for the machine itself.
func TestTailnetGateRefusesWhenWhoIsFails(t *testing.T) {
	src := ownerTailnet()
	src.whoErr = errors.New("connection refused")
	h := gatedServer(t, src).Handler()
	if w := send(h, "GET", "/api/sessions", ipOwnerPhone); w.Code != http.StatusForbidden {
		t.Errorf("a request WhoIs could not place got %d, want 403", w.Code)
	}
	if w := send(h, "GET", "/api/tailnet-access", "127.0.0.1"); w.Code != http.StatusOK {
		t.Errorf("loopback got %d with tailscaled down, want 200", w.Code)
	}
}

// A tagged node has no person, so the owner comes from somewhere else. This
// box is exactly that case: the host is tag:linux.
func TestTailnetOwnerOfATaggedNode(t *testing.T) {
	src := ownerTailnet()
	src.selfLogin, src.selfTags = "", []string{"tag:linux"}

	// Nothing known at all: every PERSON keeps working (an existing install
	// must not lock its owner out the day it updates), tags are still refused.
	s := gatedServer(t, src)
	h := s.Handler()
	if w := send(h, "GET", "/api/tailnet-access", ipOwnerPhone); w.Code != http.StatusOK {
		t.Fatalf("the owner's phone got %d on a tagged host with no owner set", w.Code)
	}
	if w := send(h, "GET", "/api/tailnet-access", ipServer); w.Code != http.StatusForbidden {
		t.Errorf("a tagged device got %d on a tagged host with no owner set, want 403", w.Code)
	}

	// kunai's own untagged device names the owner.
	s = gatedServer(t, src)
	s.node = nil
	s.nodes.late = &personNode{fakeNode: &fakeNode{}, login: "owner@example.com"}
	h = s.Handler()
	if w := send(h, "GET", "/api/tailnet-access", ipOwnerPhone); w.Code != http.StatusOK {
		t.Errorf("the owner's phone got %d with the owner known from kunai's device", w.Code)
	}
	if w := send(h, "GET", "/api/tailnet-access", ipStranger); w.Code != http.StatusForbidden {
		t.Errorf("another person got %d once the owner is known, want 403", w.Code)
	}

	// And the configured owner wins over guessing.
	s = gatedServer(t, src)
	s.access.Set(tailnetAccessConfig{Owner: "stranger@example.com"})
	h = s.Handler()
	if w := send(h, "GET", "/api/tailnet-access", ipStranger); w.Code != http.StatusOK {
		t.Errorf("the configured owner got %d", w.Code)
	}
	if w := send(h, "GET", "/api/tailnet-access", ipOwnerPhone); w.Code != http.StatusForbidden {
		t.Errorf("a person who is not the configured owner got %d, want 403", w.Code)
	}
}

type personNode struct {
	*fakeNode
	login string
}

func (p *personNode) SelfStatus(context.Context) (*ipnstate.Status, error) {
	return (&fakeTailnet{selfLogin: p.login, selfIP: "100.64.9.9"}).SelfStatus(context.Background())
}

func TestTailnetPolicyFrom(t *testing.T) {
	cases := []struct {
		name        string
		cfg         tailnetAccessConfig
		self, other string
		owners      []string
		anyUser     bool
	}{
		{"the node's own person", tailnetAccessConfig{}, "a@x.com", "", []string{"a@x.com"}, false},
		{"configured and own person both", tailnetAccessConfig{Owner: "b@x.com"}, "a@x.com", "", []string{"b@x.com", "a@x.com"}, false},
		{"tagged: configured", tailnetAccessConfig{Owner: "b@x.com"}, "", "c@x.com", []string{"b@x.com"}, false},
		{"tagged: last seen beats another node", tailnetAccessConfig{LastOwners: map[string]string{"host": "d@x.com"}}, "", "c@x.com", []string{"d@x.com"}, false},
		{"tagged: another node", tailnetAccessConfig{}, "", "c@x.com", []string{"c@x.com"}, false},
		{"tagged: nothing known", tailnetAccessConfig{}, "", "", nil, true},
	}
	for _, c := range cases {
		p := policyFrom(c.cfg, "host", c.self, c.other)
		if !reflect.DeepEqual(p.Owners, c.owners) || p.AnyUser != c.anyUser {
			t.Errorf("%s: owners %v any %v, want %v %v", c.name, p.Owners, p.AnyUser, c.owners, c.anyUser)
		}
	}
}

// Settings must not be able to lock out the device it is being used from.
func TestTailnetAccessRefusesToLockOutTheEditor(t *testing.T) {
	src := ownerTailnet()
	src.selfLogin, src.selfTags = "", []string{"tag:linux"}
	s := gatedServer(t, src)
	s.access.Set(tailnetAccessConfig{Owner: "owner@example.com"})
	h := s.Handler()

	post := func(body, from string) *httptest.ResponseRecorder {
		r := httptest.NewRequest("POST", "/api/tailnet-access", strings.NewReader(body))
		r.RemoteAddr = from + ":41641"
		w := httptest.NewRecorder()
		h.ServeHTTP(w, r)
		return w
	}
	if w := post(`{"owner":"someone-else@example.com"}`, ipOwnerPhone); w.Code != http.StatusBadRequest || !strings.Contains(w.Body.String(), "lock out") {
		t.Errorf("handing the machine to somebody else from the owner's phone got %d %s, want a refusal", w.Code, w.Body)
	}
	if w := post(`{"owner":"owner@example.com","allowed":["friend@example.com"]}`, ipOwnerPhone); w.Code != http.StatusOK {
		t.Errorf("adding a friend got %d %s", w.Code, w.Body)
	}
	if w := post(`{"owner":"not a login"}`, ipOwnerPhone); w.Code != http.StatusBadRequest {
		t.Errorf("a malformed owner got %d, want 400", w.Code)
	}
	// From the machine itself anything goes: loopback is always the way back.
	if w := post(`{"owner":"someone-else@example.com"}`, "127.0.0.1"); w.Code != http.StatusOK {
		t.Errorf("changing the owner from the machine itself got %d %s", w.Code, w.Body)
	}
	if got := loadTailnetAccess(s.cfg.DataDir).Get().Owner; got != "someone-else@example.com" {
		t.Errorf("saved owner %q", got)
	}
}

// The last owner is remembered per node, so a node that is later tagged still
// knows whose it is.
func TestTailnetAccessRemembersTheLastOwner(t *testing.T) {
	dir := t.TempDir()
	a := loadTailnetAccess(dir)
	a.SawOwner("node", "Owner@Example.com")
	a.SawOwner("host", "work@corp.example")
	b := loadTailnetAccess(dir)
	if got := b.Get().lastOwner("node"); got != "owner@example.com" {
		t.Errorf("node last owner %q", got)
	}
	if got := b.Get().lastOwner("host"); got != "work@corp.example" {
		t.Errorf("host last owner %q", got)
	}
	if _, err := filepath.Abs(dir); err != nil {
		t.Fatal(err)
	}
}

// A tagged node's placeholder person is never a person.
func TestWhoFromATaggedNodeHasNoPerson(t *testing.T) {
	w, err := whoFrom(taggedDevice("build-box", "tag:server"))
	if err != nil || w.Login != "" || len(w.Tags) != 1 {
		t.Fatalf("got %+v %v", w, err)
	}
	w, err = whoFrom(person("Me@X.com", "phone"))
	if err != nil || w.Login != "me@x.com" {
		t.Fatalf("got %+v %v", w, err)
	}
}

// Discovery keeps a kunai it is not allowed to read stats from, by the marker
// its refusal carries, and still ignores anything else that answers 403.
func TestDiscoveryListsAKunaiThatRefusesIt(t *testing.T) {
	refusing := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		writeJSON(w, http.StatusForbidden, map[string]any{"error": "no", "kunai": "refused"})
	}))
	defer refusing.Close()
	other := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Error(w, "forbidden", http.StatusForbidden)
	}))
	defer other.Close()
	// The probe verifies certificates; httptest's are self-signed, so this
	// only checks the decision on a response, through a trusting client.
	if !probeAnswer(t, refusing) {
		t.Errorf("a refusing kunai was not recognised")
	}
	if probeAnswer(t, other) {
		t.Errorf("a plain 403 was taken for a kunai")
	}
}

func probeAnswer(t *testing.T, srv *httptest.Server) bool {
	t.Helper()
	old := probeClient
	probeClient = srv.Client
	defer func() { probeClient = old }()
	return probeKunaiOnce(srv.URL)
}
