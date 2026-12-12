package server

import (
	"testing"
	"time"
)

func reach(d *discoveryCache, id string, now time.Time) string {
	d.mu.Lock()
	defer d.mu.Unlock()
	return d.reachLocked(id, now)
}

// Before any scan has answered, nothing is known about any peer, and nothing
// may be reported online.
func TestReachUnknownBeforeAnyScan(t *testing.T) {
	var d discoveryCache
	if got := reach(&d, "linux", time.Now()); got != reachUnknown {
		t.Fatalf("reach before a scan = %q, want unknown", got)
	}
}

// Online needs both halves of current evidence: tailscale says up AND the probe
// answered in that same scan.
func TestReachOnlineOnlyFromAFreshAnsweringScan(t *testing.T) {
	var d discoveryCache
	t0 := time.Now()
	d.merge([]MachineInfo{peer("linux")}, map[string]bool{"linux": true, "mac": true}, true, t0)
	if got := reach(&d, "linux", t0); got != reachOnline {
		t.Fatalf("linux answered and is up: %q, want online", got)
	}
	// Up on the tailnet, probe did not answer: kept, but not claimed.
	if got := reach(&d, "mac", t0); got != reachUnknown {
		t.Fatalf("mac up but silent: %q, want unknown", got)
	}
}

// The owner's case: ubuntu is in machines.json, tailscale says it is offline.
// That is offline at once, not after a client's request times out against it.
func TestReachOfflineWhenTailscaleSaysSo(t *testing.T) {
	var d discoveryCache
	t0 := time.Now()
	d.merge(nil, map[string]bool{"kunai-ubuntu": false}, true, t0)
	if got := reach(&d, "kunai-ubuntu", t0); got != reachOffline {
		t.Fatalf("reach = %q, want offline", got)
	}
	// A manual peer tailscale has never heard of is unknown, never online.
	if got := reach(&d, "elsewhere", t0); got != reachUnknown {
		t.Fatalf("unheard-of peer = %q, want unknown", got)
	}
}

// The sticky cache keeps a peer listed for peerTTL after it stops answering.
// It must not keep it ONLINE for that window: membership is sticky, reach is
// only what the last scan said.
func TestReachIsNotStickyLikeMembership(t *testing.T) {
	var d discoveryCache
	t0 := time.Now()
	d.merge([]MachineInfo{peer("linux")}, map[string]bool{"linux": true}, true, t0)

	// linux goes down: tailscale reports it offline, the probe gets nothing.
	t1 := t0.Add(time.Minute)
	d.merge(nil, map[string]bool{"linux": false}, true, t1)
	d.mu.Lock()
	listed := idsOf(d.currentLocked())["linux"]
	d.mu.Unlock()
	if !listed {
		t.Fatal("a peer seen a minute ago must still be listed (sticky membership)")
	}
	if got := reach(&d, "linux", t1); got != reachOffline {
		t.Fatalf("listed but down: %q, want offline", got)
	}
}

// A good answer goes stale: once scans stop landing (tailscale failing, say),
// what the last one said stops counting.
func TestReachGoesUnknownWhenScansStop(t *testing.T) {
	var d discoveryCache
	t0 := time.Now()
	d.merge([]MachineInfo{peer("linux")}, map[string]bool{"linux": true}, true, t0)
	d.merge(nil, nil, false, t0.Add(time.Minute)) // tailscale could not be asked
	if got := reach(&d, "linux", t0.Add(time.Minute)); got != reachOnline {
		t.Fatalf("one failed scan inside the window: %q, want online still", got)
	}
	if got := reach(&d, "linux", t0.Add(reachFresh+time.Second)); got != reachUnknown {
		t.Fatalf("stale scan: %q, want unknown", got)
	}
}
