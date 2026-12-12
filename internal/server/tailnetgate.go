package server

// The tailnet gate: who may drive kunai over the tailnet.
//
// kunai used to treat the tailnet as its whole perimeter: any device that could
// reach the port could create a session, which is a shell on the machine. That
// is fine for a tailnet of one person's phone and laptop, and wrong the moment
// the tailnet holds anything else -- a server, a shared device, another
// person, or a kunai on a cloud box that might one day be compromised. A node
// key stolen from any of those drove every kunai on the tailnet.
//
// So every request arriving on a TAILNET listener is identified with
// Tailscale's own WhoIs, which names the device and the person behind the
// connection from the WireGuard key it came in on. Nothing about it can be
// forged from inside the request: no header, no cookie, no token. Then:
//
//   - the OWNER (any device signed in as the person who owns this machine's
//     node), anybody on the allowed list in tailnet-access.json, and this
//     machine itself get everything;
//   - another kunai (a device tagged tag:kunai) gets only the few routes one
//     machine of the fleet calls on another (machineRoutes), so a compromised
//     peer can wake the owner's phone and read stats, and nothing more;
//   - everybody else, and any request WhoIs cannot place, is refused.
//
// It fails closed. A WhoIs error is a refusal, never a pass.
//
// What is never gated, because each has its own perimeter: the loopback
// listener and local mode (the machine itself is always the way back in), the
// LAN listeners (their PIN), and the public share gate and Funnel (a separate
// mux on a separate listener that serves nothing but share routes).

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"net"
	"net/http"
	"net/netip"
	"os/exec"
	"strings"
	"sync"
	"time"

	"tailscale.com/client/local"
	"tailscale.com/client/tailscale/apitype"
	"tailscale.com/ipn/ipnstate"
)

// kunaiTag marks a device as one of the fleet, and nothing more. A device
// carrying it reaches machineRoutes and no other route.
const kunaiTag = "tag:kunai"

// machineRoutes are the only routes one kunai calls on another, server to
// server. Written as an allowlist, so a route added later is closed to a peer
// by default; pinned by TestTailnetGatePeerRoutesArePinned.
//
//   - GET /api/stats: the hub's discovery probe (discover.go), which is how a
//     peer "appears on its own".
//   - POST /api/push/relay: a peer handing a wake-up to the hub, which holds
//     the phone's push subscription (pushfwd.go). The payload is generic.
//   - POST /api/power/relay: the same for a power alert (power.go), which
//     carries a machine name, an event and a battery level, nothing more.
//   - POST /api/power/stop: the hub asking a peer to stop its working
//     sessions, for the "Stop N sessions" button on a low-battery alert in
//     Telegram. The most a stolen peer key buys with it is the Stop button:
//     turns end, nothing is deleted, every session stays resumable.
var machineRoutes = map[string]bool{
	"GET /api/stats":        true,
	"POST /api/push/relay":  true,
	"POST /api/power/relay": true,
	"POST /api/power/stop":  true,
}

func isMachineRoute(method, path string) bool {
	return machineRoutes[method+" "+path]
}

// tailnetWho is what the gate needs to know about the device behind a request.
type tailnetWho struct {
	Self   bool     // the request came from this machine's own address
	Login  string   // the person it is signed in as; empty for a tagged device
	Tags   []string // the device's tags; a tagged device has no person
	Device string   // its name, for the refusal and the log
}

func (w *tailnetWho) hasTag(tag string) bool {
	for _, t := range w.Tags {
		if t == tag {
			return true
		}
	}
	return false
}

// tailnetPolicy is who gets in, resolved from the node's own identity and
// tailnet-access.json.
type tailnetPolicy struct {
	Owners  []string // lowercased login names with full access
	Allowed []string // more people with full access, from tailnet-access.json
	// AnyUser is the fallback for a machine whose owner cannot be known: its
	// node is tagged, so it has no person, and no owner has been set or ever
	// seen. Every device signed in as a PERSON keeps working (which on a
	// personal tailnet is exactly the owner), and tagged devices other than
	// tag:kunai are still refused. Refusing everybody instead would lock the
	// owner's phone out of an existing install the day it updated.
	AnyUser bool
}

func (p tailnetPolicy) full(login string) bool {
	login = strings.ToLower(strings.TrimSpace(login))
	if login == "" {
		return false
	}
	for _, o := range p.Owners {
		if o == login {
			return true
		}
	}
	for _, a := range p.Allowed {
		if a == login {
			return true
		}
	}
	return false
}

// decideTailnet is the gate's whole decision, kept pure so the table can be
// tested without a tailnet. It returns "" to let the request through, or the
// reason it is refused.
func decideTailnet(who *tailnetWho, whoErr error, method, path string, p tailnetPolicy) string {
	if whoErr != nil || who == nil {
		return "this device could not be identified on the tailnet"
	}
	if who.Self {
		return ""
	}
	tagged := len(who.Tags) > 0
	if !tagged {
		if p.full(who.Login) {
			return ""
		}
		if p.AnyUser && who.Login != "" {
			return ""
		}
		return fmt.Sprintf("%s is signed in as %s, who is not this machine's owner", who.Device, who.Login)
	}
	if who.hasTag(kunaiTag) {
		if isMachineRoute(method, path) {
			return ""
		}
		return fmt.Sprintf("%s is another kunai, which may only reach the routes machines use", who.Device)
	}
	return fmt.Sprintf("%s is a tagged device (%s), not this machine's owner", who.Device, strings.Join(who.Tags, ", "))
}

// tailnetSource is one tailnet this machine is on: the host's tailscaled, or
// kunai's own device.
type tailnetSource interface {
	WhoIs(ctx context.Context, remoteAddr string) (*apitype.WhoIsResponse, error)
	SelfStatus(ctx context.Context) (*ipnstate.Status, error)
}

// hostTailnet talks to the machine's own tailscaled: the local API first, and
// the CLI if that cannot be reached (found the way discovery finds it).
type hostTailnet struct{ lc local.Client }

func (h *hostTailnet) WhoIs(ctx context.Context, remoteAddr string) (*apitype.WhoIsResponse, error) {
	res, err := h.lc.WhoIs(ctx, remoteAddr)
	if err == nil {
		return res, nil
	}
	if errors.Is(err, local.ErrPeerNotFound) {
		return nil, err
	}
	var out apitype.WhoIsResponse
	if cerr := tailscaleJSON(ctx, &out, "whois", "--json", remoteAddr); cerr != nil {
		return nil, fmt.Errorf("whois: %v (cli: %v)", err, cerr)
	}
	return &out, nil
}

func (h *hostTailnet) SelfStatus(ctx context.Context) (*ipnstate.Status, error) {
	st, err := h.lc.StatusWithoutPeers(ctx)
	if err == nil {
		return st, nil
	}
	var out ipnstate.Status
	if cerr := tailscaleJSON(ctx, &out, "status", "--json", "--peers=false"); cerr != nil {
		return nil, fmt.Errorf("status: %v (cli: %v)", err, cerr)
	}
	return &out, nil
}

func tailscaleJSON(ctx context.Context, v any, args ...string) error {
	bin := tailscaleBin()
	if bin == "" {
		return errors.New("no tailscale CLI")
	}
	ctx, cancel := context.WithTimeout(ctx, 4*time.Second)
	defer cancel()
	out, err := exec.CommandContext(ctx, bin, args...).Output()
	if err != nil {
		return err
	}
	return json.Unmarshal(out, v)
}

// selfIdentity is what a source's own status says about this machine on it.
type selfIdentity struct {
	Login  string // the person the node is signed in as; empty when tagged
	Tagged bool
	IPs    []netip.Addr
}

func readSelf(ctx context.Context, src tailnetSource) (selfIdentity, error) {
	if src == nil {
		return selfIdentity{}, errors.New("no tailnet")
	}
	st, err := src.SelfStatus(ctx)
	if err != nil {
		return selfIdentity{}, err
	}
	if st == nil || st.Self == nil {
		return selfIdentity{}, errors.New("not signed in")
	}
	id := selfIdentity{IPs: st.Self.TailscaleIPs}
	if st.Self.Tags != nil && st.Self.Tags.Len() > 0 {
		id.Tagged = true
		return id, nil
	}
	if u, ok := st.User[st.Self.UserID]; ok {
		id.Login = strings.ToLower(u.LoginName)
	}
	return id, nil
}

// whoFrom reduces a WhoIs answer to what the gate decides on.
func whoFrom(res *apitype.WhoIsResponse) (*tailnetWho, error) {
	if res == nil || res.Node == nil {
		return nil, errors.New("whois: no node")
	}
	w := &tailnetWho{Device: strings.TrimSuffix(res.Node.Name, ".")}
	if w.Device == "" {
		w.Device = res.Node.ComputedName
	}
	if res.Node.IsTagged() {
		w.Tags = append([]string(nil), res.Node.Tags...)
		return w, nil
	}
	if res.UserProfile == nil || res.UserProfile.LoginName == "" {
		return nil, errors.New("whois: no user")
	}
	w.Login = strings.ToLower(res.UserProfile.LoginName)
	return w, nil
}

const (
	whoisTTL      = 60 * time.Second
	whoisErrTTL   = 5 * time.Second
	policyTTL     = 60 * time.Second
	refusalLogTTL = time.Hour
)

type whoEntry struct {
	who *tailnetWho
	err error
	at  time.Time
}

// tailnetGate guards one tailnet listener.
type tailnetGate struct {
	name   string // "host" or "node", for the log
	src    func() tailnetSource
	others func() []tailnetSource // the machine's other tailnets, for an owner
	access *tailnetAccess
	now    func() time.Time

	mu        sync.Mutex
	whos      map[string]whoEntry
	policy    tailnetPolicy
	self      selfIdentity
	policyAt  time.Time
	refusals  map[string]time.Time
	saidGuess bool
	// The people the last policy was resolved from, kept for policyWith.
	selfLogin, otherLogin string
}

func newTailnetGate(name string, src func() tailnetSource, others func() []tailnetSource, access *tailnetAccess) *tailnetGate {
	return &tailnetGate{
		name: name, src: src, others: others, access: access, now: time.Now,
		whos: map[string]whoEntry{}, refusals: map[string]time.Time{},
	}
}

type tailnetWhoKey struct{}

// tailnetWhoOf is the identity the gate put on a request, nil when the request
// did not come through a tailnet gate (loopback, the LAN).
func tailnetWhoOf(r *http.Request) *tailnetWho {
	w, _ := r.Context().Value(tailnetWhoKey{}).(*tailnetWho)
	return w
}

type tailnetGateKey struct{}

// gateOf is the gate a request came through, nil off the tailnet.
func gateOf(r *http.Request) *tailnetGate {
	g, _ := r.Context().Value(tailnetGateKey{}).(*tailnetGate)
	return g
}

func (g *tailnetGate) wrap(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		ip, ok := remoteIP(r)
		if ok && ip.IsLoopback() {
			next.ServeHTTP(w, r) // the machine itself: always the way back in
			return
		}
		// The policy first: it also learns this machine's own addresses, which
		// is what lets a request from the machine itself through on a tagged
		// node that has no person to match.
		pol := g.currentPolicy(r.Context())
		var who *tailnetWho
		var err error
		if !ok {
			err = errors.New("no remote address")
		} else {
			who, err = g.identify(r.Context(), ip, r.RemoteAddr)
		}
		if why := decideTailnet(who, err, r.Method, r.URL.Path, pol); why != "" {
			g.logRefusal(ip.String(), why, err)
			writeJSON(w, http.StatusForbidden, map[string]any{
				"error": "This kunai only answers its owner's devices: " + why + ". The owner can allow it in Settings > Network.",
				// Says "a kunai is here" and nothing else, so the hub's discovery
				// can still list a machine whose stats it is not allowed to read.
				"kunai": "refused",
			})
			return
		}
		ctx := context.WithValue(r.Context(), tailnetGateKey{}, g)
		if who != nil {
			ctx = context.WithValue(ctx, tailnetWhoKey{}, who)
		}
		next.ServeHTTP(w, r.WithContext(ctx))
	})
}

func remoteIP(r *http.Request) (netip.Addr, bool) {
	host, _, err := net.SplitHostPort(r.RemoteAddr)
	if err != nil {
		host = r.RemoteAddr
	}
	ip, err := netip.ParseAddr(host)
	if err != nil {
		return netip.Addr{}, false
	}
	return ip.Unmap(), true
}

// identify asks WhoIs, cached per remote IP: a connection's port changes, the
// device behind its address does not.
func (g *tailnetGate) identify(ctx context.Context, ip netip.Addr, remoteAddr string) (*tailnetWho, error) {
	key := ip.String()
	now := g.now()
	g.mu.Lock()
	if e, ok := g.whos[key]; ok {
		ttl := whoisTTL
		if e.err != nil {
			ttl = whoisErrTTL
		}
		if now.Sub(e.at) < ttl {
			g.mu.Unlock()
			return e.who, e.err
		}
	}
	self := g.self
	g.mu.Unlock()

	var who *tailnetWho
	var err error
	if containsIP(self.IPs, ip) {
		who = &tailnetWho{Self: true, Device: "this machine"}
	} else if src := g.src(); src == nil {
		err = errors.New("tailnet is not running")
	} else {
		cctx, cancel := context.WithTimeout(ctx, 5*time.Second)
		var res *apitype.WhoIsResponse
		res, err = src.WhoIs(cctx, remoteAddr)
		cancel()
		if err == nil {
			who, err = whoFrom(res)
		}
	}
	g.mu.Lock()
	if len(g.whos) > 4096 { // an attacker cannot grow this without bound
		g.whos = map[string]whoEntry{}
	}
	g.whos[key] = whoEntry{who: who, err: err, at: now}
	g.mu.Unlock()
	return who, err
}

func containsIP(ips []netip.Addr, ip netip.Addr) bool {
	for _, a := range ips {
		if a.Unmap() == ip {
			return true
		}
	}
	return false
}

// currentPolicy resolves who the owner is, at most once a minute.
//
// The owner is, in order: the person set in tailnet-access.json together with
// the person this listener's own node is signed in as (both, so a wrong entry
// cannot lock out an untagged machine's own user); failing both, the person
// this node was last seen signed in as; failing that, the person one of this
// machine's OTHER tailnet nodes is signed in as; and only when nothing at all
// is known, any device signed in as a person (AnyUser), said once in the log.
func (g *tailnetGate) currentPolicy(ctx context.Context) tailnetPolicy {
	now := g.now()
	g.mu.Lock()
	if !g.policyAt.IsZero() && now.Sub(g.policyAt) < policyTTL {
		p := g.policy
		g.mu.Unlock()
		return p
	}
	g.mu.Unlock()

	sctx, cancel := context.WithTimeout(ctx, 5*time.Second)
	defer cancel()
	self, selfErr := readSelf(sctx, g.src())
	other := ""
	if self.Login == "" && g.others != nil {
		for _, o := range g.others() {
			if id, err := readSelf(sctx, o); err == nil && id.Login != "" {
				other = id.Login
				break
			}
		}
	}
	g.access.SawOwner(g.name, self.Login)
	p := policyFrom(g.access.Get(), g.name, self.Login, other)

	g.mu.Lock()
	defer g.mu.Unlock()
	g.selfLogin, g.otherLogin = self.Login, other
	if selfErr == nil {
		g.self = self
	} else if g.policyAt.IsZero() {
		log.Printf("tailnet gate (%s): cannot read this machine's own tailnet identity yet: %v", g.name, selfErr)
	}
	if p.AnyUser && !g.saidGuess {
		g.saidGuess = true
		log.Printf("tailnet gate (%s): this machine's owner is not known (its tailnet node is tagged and no owner is set), so every device signed in as a person is let in; set the owner in Settings > Network", g.name)
	}
	g.policy, g.policyAt = p, now
	return p
}

// policyFrom is the owner rule, pure. node names the listener's node ("host"
// or "node"); selfLogin is the person that node is signed in as (empty when
// tagged or unreadable); otherLogin the person another of this machine's
// tailnet nodes is signed in as.
func policyFrom(cfg tailnetAccessConfig, node, selfLogin, otherLogin string) tailnetPolicy {
	var owners []string
	add := func(l string) {
		l = strings.ToLower(strings.TrimSpace(l))
		if l != "" {
			owners = appendUnique(owners, l)
		}
	}
	add(cfg.Owner)
	add(selfLogin)
	if len(owners) == 0 {
		add(cfg.LastOwners[node])
	}
	if len(owners) == 0 {
		add(otherLogin)
	}
	return tailnetPolicy{Owners: owners, Allowed: normLogins(cfg.Allowed), AnyUser: len(owners) == 0}
}

// policyWith is the policy a changed tailnet-access.json would produce, for
// refusing a change that would lock out the device making it.
func (g *tailnetGate) policyWith(ctx context.Context, cfg tailnetAccessConfig) tailnetPolicy {
	g.currentPolicy(ctx)
	g.mu.Lock()
	self, other := g.selfLogin, g.otherLogin
	g.mu.Unlock()
	return policyFrom(cfg, g.name, self, other)
}

// forget drops the cached policy, so a change in Settings applies at once.
func (g *tailnetGate) forget() {
	g.mu.Lock()
	g.policyAt = time.Time{}
	g.mu.Unlock()
}

func (g *tailnetGate) logRefusal(src, why string, err error) {
	key := src + "|" + why
	now := g.now()
	g.mu.Lock()
	last, seen := g.refusals[key]
	if seen && now.Sub(last) < refusalLogTTL {
		g.mu.Unlock()
		return
	}
	if len(g.refusals) > 4096 {
		g.refusals = map[string]time.Time{}
	}
	g.refusals[key] = now
	g.mu.Unlock()
	if err != nil {
		log.Printf("tailnet gate (%s): refused %s: %s (%v)", g.name, src, why, err)
		return
	}
	log.Printf("tailnet gate (%s): refused %s: %s", g.name, src, why)
}

func normLogins(in []string) []string {
	out := make([]string, 0, len(in))
	for _, l := range in {
		if l = strings.ToLower(strings.TrimSpace(l)); l != "" {
			out = append(out, l)
		}
	}
	return out
}

// tailnetGates holds one gate per tailnet listener: the host's main address
// and each of kunai's own devices.
type tailnetGates struct {
	mu    sync.Mutex
	host  *tailnetGate
	nodes []*tailnetGate
	// hostT is the machine's own tailscaled; a test puts a fake here.
	hostT tailnetSource
}

func (s *Server) hostTailnet() tailnetSource {
	s.gates.mu.Lock()
	defer s.gates.mu.Unlock()
	if s.gates.hostT == nil {
		s.gates.hostT = &hostTailnet{}
	}
	return s.gates.hostT
}

// hostGate guards the main listener when it is a tailnet address.
func (s *Server) hostGate() *tailnetGate {
	ht := s.hostTailnet()
	s.gates.mu.Lock()
	defer s.gates.mu.Unlock()
	if s.gates.host == nil {
		s.gates.host = newTailnetGate("host", func() tailnetSource { return ht }, s.nodeSources, s.access)
	}
	return s.gates.host
}

// nodeGate guards one of kunai's own tailnet devices.
func (s *Server) nodeGate(src func() tailnetSource) *tailnetGate {
	ht := s.hostTailnet()
	g := newTailnetGate("node", src, func() []tailnetSource { return []tailnetSource{ht} }, s.access)
	s.gates.mu.Lock()
	s.gates.nodes = append(s.gates.nodes, g)
	s.gates.mu.Unlock()
	return g
}

// nodeSources are kunai's own devices that are running, for the host gate's
// owner fallback.
func (s *Server) nodeSources() []tailnetSource {
	var out []tailnetSource
	s.nodes.mu.Lock()
	late, bootOff := s.nodes.late, s.nodes.bootOff
	s.nodes.mu.Unlock()
	if late != nil {
		out = append(out, late)
	}
	if s.node != nil && !bootOff {
		out = append(out, s.node)
	}
	return out
}

// anyTailnetGate is a gate to read the policy from for a request that did not
// come through one (Settings opened on the machine itself).
func (s *Server) anyTailnetGate() *tailnetGate {
	s.gates.mu.Lock()
	defer s.gates.mu.Unlock()
	if len(s.gates.nodes) > 0 {
		return s.gates.nodes[len(s.gates.nodes)-1]
	}
	return s.gates.host
}

// forgetTailnetPolicy makes every gate re-read who is allowed.
func (s *Server) forgetTailnetPolicy() {
	s.gates.mu.Lock()
	gs := append([]*tailnetGate{s.gates.host}, s.gates.nodes...)
	s.gates.mu.Unlock()
	for _, g := range gs {
		if g != nil {
			g.forget()
		}
	}
}
