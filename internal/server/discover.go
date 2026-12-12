package server

import (
	"context"
	"crypto/tls"
	"encoding/json"
	"io"
	"net"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"sort"
	"strings"
	"sync"
	"time"
)

func fileExists(p string) bool {
	_, err := os.Stat(p)
	return err == nil
}

// Peer discovery: the hub shells `tailscale status --json`, then probes each
// online peer on the Kunai port to see which ones actually run Kunai. Results
// feed GET /api/machines so peers "appear on their own". Everything here is
// server-to-server over the tailnet (no browser/CORS), so peers' valid Tailscale
// certs verify normally.

const (
	// How long a scan result stays fresh before a background refresh is kicked.
	discoverTTL = 45 * time.Second
	// How long a discovered peer is kept after it was last seen answering. A
	// single blipped scan or probe (tailscale slow, a peer's /api/stats timing
	// out for one round) must NOT drop a live machine from the fleet, so the peer
	// stays listed until it has been unreachable for this whole window. This is
	// the fix for machines flickering out of the sidebar until a hard refresh:
	// discovery is now sticky, not "gone the instant one scan comes back empty".
	peerTTL = 4 * time.Minute
	// How old the last good scan may be before what it said about a peer stops
	// counting as current. Membership is sticky for peerTTL; whether a peer is
	// ONLINE is not, because a list that keeps a machine for four minutes after
	// it vanished is fine and a green dot for those four minutes is a lie.
	reachFresh = 2 * discoverTTL
)

// What /api/machines says about whether a machine answers. Online needs
// current evidence: tailscale reporting the peer up in a scan younger than
// reachFresh AND the peer answering that scan's probe as kunai. Offline is
// tailscale reporting it down in that scan. Anything else, including a peer
// held on by the sticky cache, a manually added one tailscale has never heard
// of, and every peer once scans have gone stale, is unknown, and a client must
// not draw unknown as online.
const (
	reachOnline  = "online"
	reachOffline = "offline"
	reachUnknown = "unknown"
)

type discoveryCache struct {
	mu       sync.Mutex
	peers    map[string]seenPeer // by id; sticky across a blipped scan
	at       time.Time           // last scan where tailscale itself answered
	inflight bool
	// Never carried across answers, each replaced whole: every peer tailscale
	// last reported (true when it said Online) and when, and the peers whose
	// probe answered as kunai in the last scan (as of `at`).
	tailnet   map[string]bool
	tailnetAt time.Time
	answered  map[string]bool
}

// reachLocked says whether `id` answers, from the latest answers alone. The
// sticky membership above deliberately outlives a scan; this deliberately
// does not.
func (d *discoveryCache) reachLocked(id string, now time.Time) string {
	fresh := func(t time.Time) bool { return !t.IsZero() && now.Sub(t) <= reachFresh }
	if !fresh(d.tailnetAt) {
		return reachUnknown
	}
	online, known := d.tailnet[id]
	switch {
	case !known:
		return reachUnknown
	case !online:
		return reachOffline
	case d.answered[id] && fresh(d.at):
		return reachOnline
	}
	// Up on the tailnet, but its probe did not answer this round: kept in the
	// list (see merge), and not claimed either way.
	return reachUnknown
}

// noteTailnet records what tailscale says about every peer without probing
// any of them: enough to say offline, never enough to say online.
func (d *discoveryCache) noteTailnet(tailnet map[string]bool, now time.Time) {
	d.mu.Lock()
	defer d.mu.Unlock()
	d.tailnet = tailnet
	d.tailnetAt = now
}

// seenPeer is a discovered machine plus when it last answered as Kunai.
type seenPeer struct {
	info MachineInfo
	seen time.Time
}

// currentLocked returns the peers still within the last-seen window, sorted by
// id so the list order is stable across calls (a map would shuffle it).
func (d *discoveryCache) currentLocked() []MachineInfo {
	out := make([]MachineInfo, 0, len(d.peers))
	for _, sp := range d.peers {
		out = append(out, sp.info)
	}
	sort.Slice(out, func(i, j int) bool { return out[i].ID < out[j].ID })
	return out
}

// merge folds one scan into the sticky cache. A scan where tailscale itself
// could not be reached (ok=false) leaves the known peers untouched and does not
// advance `at`, so we retry soon rather than dropping the whole fleet over a
// transient CLI failure. A successful scan refreshes the last-seen of every peer
// it found and drops only peers unseen for the whole grace window, so a peer
// that blipped for one round keeps its recent last-seen and survives.
// tailnet is every peer tailscale reported, true when it reported it Online.
func (d *discoveryCache) merge(found []MachineInfo, tailnet map[string]bool, ok bool, now time.Time) {
	d.mu.Lock()
	defer d.mu.Unlock()
	d.inflight = false
	if !ok {
		return
	}
	if d.peers == nil {
		d.peers = map[string]seenPeer{}
	}
	d.tailnet = tailnet
	d.tailnetAt = now
	d.answered = make(map[string]bool, len(found))
	for _, m := range found {
		d.peers[m.ID] = seenPeer{info: m, seen: now}
		d.answered[m.ID] = true
	}
	// A peer tailscale still reports ONLINE has not gone anywhere just because it
	// did not answer this round's probe -- and a machine mid-turn frequently will
	// not. Keep it listed and let the client's own per-machine fetch decide the
	// status dot, which is what that dot is for. Dropping the entry instead is what
	// made a live machine vanish from the fleet for minutes at a time, since the
	// client mirrors this list and only a reload rebuilt it.
	for id, sp := range d.peers {
		if tailnet[id] {
			sp.seen = now
			d.peers[id] = sp
		}
	}
	// Only a peer the tailnet has stopped reporting is allowed to age out.
	for id, sp := range d.peers {
		if now.Sub(sp.seen) > peerTTL {
			delete(d.peers, id)
		}
	}
	d.at = now
}

// handleDiscover forces a fresh scan and returns Kunai-running peers.
func (s *Server) handleDiscover(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, s.discover(true))
}

// discoverCached returns the last scan, refreshing in the background when stale
// so it never adds latency to GET /api/machines.
func (s *Server) discoverCached() []MachineInfo {
	return s.discover(false)
}

func (s *Server) discover(force bool) []MachineInfo {
	if force {
		s.runScan()
		s.disco.mu.Lock()
		defer s.disco.mu.Unlock()
		return s.disco.currentLocked()
	}
	s.disco.mu.Lock()
	fresh := !s.disco.at.IsZero() && time.Since(s.disco.at) < discoverTTL
	if !fresh && !s.disco.inflight {
		// Stale (or never scanned): kick one background refresh, return what we
		// have. A refresh that finds nothing new leaves recent peers in place.
		s.disco.inflight = true
		go s.runScan()
	}
	out := s.disco.currentLocked()
	s.disco.mu.Unlock()
	return out
}

// runScan scans once and folds the result into the sticky cache.
func (s *Server) runScan() {
	found, tailnet, ok := s.scanPeers()
	s.disco.merge(found, tailnet, ok, time.Now())
}

// freshenTailnet re-reads `tailscale status` when what the cache holds is too
// old to report from. /api/machines is read once when a client connects, so
// "unknown, ask again later" there means unknown until the client gives up on
// the machine itself (15s against a tailnet peer that is down). The status
// call is local and quick; the probes are not, and stay in the background.
func (s *Server) freshenTailnet() {
	s.disco.mu.Lock()
	fresh := !s.disco.tailnetAt.IsZero() && time.Since(s.disco.tailnetAt) <= reachFresh/2
	s.disco.mu.Unlock()
	if fresh {
		return
	}
	if peers, ok := tailscalePeers(); ok {
		s.disco.noteTailnet(tailnetBySlug(peers, slugFromURL(s.cfg.PublicURL)), time.Now())
	}
}

// tailnetBySlug is every peer tailscale reported, by the id /api/machines
// files it under, true when tailscale has it Online. This machine is left out.
func tailnetBySlug(peers []tsPeer, selfSlug string) map[string]bool {
	out := make(map[string]bool, len(peers))
	for _, p := range peers {
		if p.DNSName == "" {
			continue
		}
		slug := strings.SplitN(strings.TrimSuffix(p.DNSName, "."), ".", 2)[0]
		if slug == selfSlug {
			continue
		}
		out[slug] = out[slug] || p.Online
	}
	return out
}

// machineReach is what /api/machines reports about a peer (see reachOnline).
func (s *Server) machineReach(id string) string {
	s.disco.mu.Lock()
	defer s.disco.mu.Unlock()
	return s.disco.reachLocked(id, time.Now())
}

// scanPeers lists online tailnet peers and keeps those that answer as Kunai. The
// bool is false only when tailscale itself could not be queried (missing CLI,
// timeout, parse error): the caller must treat that as "unknown", not "empty",
// so a transient failure never prunes a live peer. A true with no peers is a
// real answer (nothing on the tailnet runs Kunai).
func (s *Server) scanPeers() ([]MachineInfo, map[string]bool, bool) {
	peers, ok := tailscalePeers()
	if !ok {
		return nil, nil, false
	}
	// Every peer tailscale reports, true when it reports it up, whether or not it
	// answers as kunai. A peer up on the tailnet is demonstrably reachable, so a
	// failed probe says something about our probe, not about the machine's
	// existence; a peer it reports down is offline, which is the one thing
	// /api/machines can say about a manually added machine at once rather than
	// after a client's request has timed out against it.
	selfSlug := slugFromURL(s.cfg.PublicURL)
	tailnet := tailnetBySlug(peers, selfSlug)
	port := s.probePort()

	var wg sync.WaitGroup
	var mu sync.Mutex
	out := make([]MachineInfo, 0, len(peers))
	for _, p := range peers {
		if !p.Online || p.DNSName == "" {
			continue
		}
		host := strings.TrimSuffix(p.DNSName, ".")
		slug := strings.SplitN(host, ".", 2)[0]
		if slug == selfSlug {
			continue // don't rediscover ourselves
		}
		origin := "https://" + net.JoinHostPort(host, port)
		label := p.HostName
		if label == "" {
			label = slug
		}
		wg.Add(1)
		go func(origin, slug, label string) {
			defer wg.Done()
			if probeKunai(origin) {
				mu.Lock()
				out = append(out, MachineInfo{ID: slug, Label: label, URL: origin})
				mu.Unlock()
			}
		}(origin, slug, label)
	}
	wg.Wait()
	return out, tailnet, true
}

// --- tailscale CLI -----------------------------------------------------------

type tsStatus struct {
	Peer map[string]tsPeer `json:"Peer"`
}

type tsPeer struct {
	DNSName  string `json:"DNSName"`
	HostName string `json:"HostName"`
	Online   bool   `json:"Online"`
}

// tailscalePeers returns the tailnet peers. The bool is false when tailscale
// could not be queried at all (no CLI, timeout, unparseable output), which the
// caller must treat as "unknown" rather than "no peers".
func tailscalePeers() ([]tsPeer, bool) {
	bin := tailscaleBin()
	if bin == "" {
		return nil, false
	}
	ctx, cancel := context.WithTimeout(context.Background(), 4*time.Second)
	defer cancel()
	out, err := exec.CommandContext(ctx, bin, "status", "--json").Output()
	if err != nil {
		return nil, false
	}
	var st tsStatus
	if json.Unmarshal(out, &st) != nil {
		return nil, false
	}
	peers := make([]tsPeer, 0, len(st.Peer))
	for _, p := range st.Peer {
		peers = append(peers, p)
	}
	return peers, true
}

// tailscaleBin finds the tailscale CLI on PATH (Linux, Homebrew) or the macOS
// app bundle path used by the GUI client.
// A var so a test can answer without one being installed. The Funnel tests stub
// execOut and the bind probe already, but this lookup is a real one, so on a
// machine with no tailscale (CI, most obviously) funnelStatus bailed out before
// reaching anything under test and both of them failed there while passing on a
// developer's tailnet-joined box.
var tailscaleBin = func() string {
	if p, err := exec.LookPath("tailscale"); err == nil {
		return p
	}
	const macApp = "/Applications/Tailscale.app/Contents/MacOS/Tailscale"
	if fileExists(macApp) {
		return macApp
	}
	return ""
}

// probeKunai returns true if origin serves Kunai's stats endpoint.
// probeTimeout is generous on purpose. The probe is an HTTPS GET (TLS handshake
// included) to a peer that is very likely busy running an agent turn, and the cost
// of being wrong is asymmetric: a slow answer that we give up on used to remove the
// machine from the fleet entirely, while waiting a few extra seconds costs nothing
// (peers are probed concurrently, off the request path).
const probeTimeout = 4 * time.Second

// probeKunai reports whether a kunai is answering at origin. One retry, because a
// single dropped packet or a WireGuard rekey is not evidence that kunai is gone.
func probeKunai(origin string) bool {
	if probeKunaiOnce(origin) {
		return true
	}
	return probeKunaiOnce(origin)
}

// probeClient is the probe's HTTP client; a test swaps in one that trusts its
// own certificate.
var probeClient = func() *http.Client {
	return &http.Client{
		Timeout: probeTimeout,
		Transport: &http.Transport{
			TLSClientConfig:   &tls.Config{MinVersion: tls.VersionTLS12},
			DisableKeepAlives: true,
		},
	}
}

func probeKunaiOnce(origin string) bool {
	resp, err := probeClient().Get(origin + "/api/stats")
	if err != nil {
		return false
	}
	defer resp.Body.Close()
	var probe struct {
		Hostname string `json:"hostname"`
		OS       string `json:"os"`
		Kunai    string `json:"kunai"`
	}
	switch resp.StatusCode {
	case http.StatusOK:
		if json.NewDecoder(resp.Body).Decode(&probe) != nil {
			return false
		}
		return probe.OS != "" // a real Kunai stats payload always sets os
	case http.StatusForbidden:
		// A kunai whose tailnet gate will not show THIS machine its stats (this
		// hub is a tagged device, say) is still a kunai, and the owner's phone,
		// which talks to it directly, is let in. Listing it keeps the fleet
		// whole; reading its stats was never the point. See tailnetgate.go.
		if json.NewDecoder(io.LimitReader(resp.Body, 4096)).Decode(&probe) != nil {
			return false
		}
		return probe.Kunai == "refused"
	}
	return false
}

func (s *Server) probePort() string {
	if u, err := url.Parse(s.cfg.PublicURL); err == nil && u.Port() != "" {
		return u.Port()
	}
	if _, p, err := net.SplitHostPort(s.cfg.Addr); err == nil && p != "" {
		return p
	}
	return "8443"
}
