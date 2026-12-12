package server

import (
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/hegade/kunai/internal/power"
	"github.com/hegade/kunai/internal/session"
)

// powerRig is a server with nothing real behind its battery, clock, sessions
// or peers. Every power test drives it by hand: no sleeps, no battery.
type powerRig struct {
	s       *Server
	mu      sync.Mutex
	at      time.Time
	reading power.Status
	has     bool
	busy    int
	stops   []string
	peer    *Stats // what the peer answers; nil is no answer
	alerts  chan powerAlert
}

func newPowerRig(t *testing.T, hubURL string) *powerRig {
	t.Helper()
	dir := t.TempDir()
	r := &powerRig{at: time.Date(2026, 12, 12, 15, 15, 0, 0, time.Local), has: true}
	s := &Server{
		cfg:      Config{DataDir: dir, HubURL: hubURL, PublicURL: "https://linux.tail1234.ts.net:8443"},
		machines: newMachineStore(filepath.Join(dir, "machines.json")),
		fleet:    newFleetHub(),
	}
	p := &powerState{settings: power.DefaultSettings(), tracker: power.NewTracker()}
	p.read = func() (power.Status, bool) { r.mu.Lock(); defer r.mu.Unlock(); return r.reading, r.has }
	p.now = func() time.Time { r.mu.Lock(); defer r.mu.Unlock(); return r.at }
	// The machine's own name, never the host running the test: CI's is
	// ip-10-0-..., and the words name the machine.
	p.host = func() string { return "linux.local" }
	p.busy = func() int { r.mu.Lock(); defer r.mu.Unlock(); return r.busy }
	p.stop = func(reason string) int {
		r.mu.Lock()
		defer r.mu.Unlock()
		r.stops = append(r.stops, reason)
		n := r.busy
		r.busy = 0
		return n
	}
	p.fetch = func(ctx context.Context, url string) (*Stats, error) {
		r.mu.Lock()
		defer r.mu.Unlock()
		if r.peer == nil {
			return nil, errors.New("no answer")
		}
		cp := *r.peer
		return &cp, nil
	}
	s.power = p
	r.s = s
	r.alerts = s.fleet.subscribeAlerts()
	return r
}

func (r *powerRig) set(st power.Status) { r.mu.Lock(); r.reading = st; r.mu.Unlock() }
func (r *powerRig) advance(d time.Duration) { r.mu.Lock(); r.at = r.at.Add(d); r.mu.Unlock() }

// sent drains what reached the desktop channel (deliverPower is synchronous on
// the hub, so everything a tick sent is already there).
func (r *powerRig) sent() []powerAlert {
	var out []powerAlert
	for {
		select {
		case a := <-r.alerts:
			out = append(out, a)
		default:
			return out
		}
	}
}

func bat(level, left int) power.Status {
	return power.Status{Level: level, Source: power.SourceBattery, MinutesLeft: left}
}

func TestPowerUnplugIsDebouncedThenSentOnce(t *testing.T) {
	r := newPowerRig(t, "")
	r.set(power.Status{Level: 64, Source: power.SourceAC, Charging: true})
	r.s.powerTick()
	r.set(bat(64, 105))
	r.advance(10 * time.Second)
	r.s.powerTick()
	if got := r.sent(); len(got) != 0 {
		t.Fatalf("sent inside the debounce: %+v", got)
	}
	r.advance(10 * time.Second)
	r.s.powerTick()
	if got := r.sent(); len(got) != 0 {
		t.Fatalf("sent 10s after the unplug was first seen: %+v", got)
	}
	r.advance(10 * time.Second)
	r.s.powerTick()
	got := r.sent()
	if len(got) != 1 || got[0].Title != "linux is on battery" ||
		got[0].Body != "Unplugged from power with 64% left, about 1 h 45 min." {
		t.Fatalf("got %+v", got)
	}
	if got[0].Machine != "linux" {
		t.Fatalf("machine id %q", got[0].Machine)
	}
}

func TestPowerLowRearmsOnlyAfterCharging(t *testing.T) {
	r := newPowerRig(t, "")
	r.busy = 2
	r.set(bat(21, 35))
	r.s.powerTick()
	r.set(bat(20, 33))
	r.advance(time.Minute)
	r.s.powerTick()
	got := r.sent()
	if len(got) != 1 || got[0].Title != "linux battery at 20%" ||
		got[0].Body != "About 33 min left on battery. Plug it in to keep its 2 sessions running." {
		t.Fatalf("got %+v", got)
	}
	for _, lvl := range []int{19, 20, 21, 19} {
		r.set(bat(lvl, 30))
		r.advance(time.Minute)
		r.s.powerTick()
	}
	if got := r.sent(); len(got) != 0 {
		t.Fatalf("flapped: %+v", got)
	}
}

// At critical with the switch on, the alert goes out FIRST and then the working
// sessions are stopped, with the battery named as the reason.
func TestPowerStopsSessionsAtCriticalAndSaysSoFirst(t *testing.T) {
	r := newPowerRig(t, "")
	r.s.power.settings.StopAtCritical = true
	r.busy = 2
	r.set(bat(7, 12))
	r.s.powerTick()
	r.sent()
	r.set(bat(5, 8))
	r.advance(time.Minute)
	r.s.powerTick()
	got := r.sent()
	if len(got) != 1 || got[0].Body != "Stopping its 2 sessions now, so no edit is cut off halfway." {
		t.Fatalf("got %+v", got)
	}
	if len(r.stops) != 1 || r.stops[0] != powerStopReason {
		t.Fatalf("stops %v", r.stops)
	}
}

func TestPowerCriticalLeavesSessionsAloneByDefault(t *testing.T) {
	r := newPowerRig(t, "")
	r.busy = 2
	r.set(bat(7, 12))
	r.s.powerTick()
	r.sent()
	r.set(bat(5, 8))
	r.advance(time.Minute)
	r.s.powerTick()
	got := r.sent()
	if len(got) != 1 || got[0].Body != "About 8 min left. Plug it in now." || len(r.stops) != 0 {
		t.Fatalf("got %+v, stops %v", got, r.stops)
	}
}

// The button on the alert stops here and says how many, through the same path.
func TestPowerStopButtonStopsAndAnnounces(t *testing.T) {
	r := newPowerRig(t, "")
	r.busy = 2
	r.set(bat(18, 30))
	n, err := r.s.powerStopMachine(context.Background(), "linux")
	if err != nil || n != 2 {
		t.Fatalf("stopped %d, %v", n, err)
	}
	got := r.sent()
	if len(got) != 1 || got[0].Title != "Stopped 2 sessions on linux" || got[0].Body != "Reopen them from Recent once it has power." {
		t.Fatalf("got %+v", got)
	}
	// Nothing running: nothing to say.
	if n, _ := r.s.powerStopMachine(context.Background(), "linux"); n != 0 || len(r.sent()) != 0 {
		t.Fatal("announced stopping nothing")
	}
}

func TestPowerNoBatteryDoesNothing(t *testing.T) {
	r := newPowerRig(t, "")
	r.has = false
	for i := 0; i < 5; i++ {
		r.s.powerTick()
		r.advance(time.Minute)
	}
	if got := r.sent(); len(got) != 0 {
		t.Fatalf("a machine with no battery alerted: %+v", got)
	}
	if info := r.s.powerInfoNow(); info.Battery || info.Status != nil {
		t.Fatalf("no battery reported as one: %+v", info)
	}
}

// The hub: a peer last seen on battery that stops answering for two minutes
// gets "went offline", once; coming back says so; one on power never does.
func TestPowerHubSaysAPeerOnBatteryWentOffline(t *testing.T) {
	r := newPowerRig(t, "")
	r.s.machines.add(MachineInfo{ID: "mbp", Label: "mbp", URL: "https://mbp.tail1234.ts.net:8443"})
	st := bat(12, 20)
	set := power.DefaultSettings()
	r.peer = &Stats{Hostname: "mbp.local", Power: &st, PowerAlerts: &set}
	ctx := context.Background()
	r.s.powerPeerRound(ctx)
	seenAt := r.at

	r.peer = nil
	r.advance(60 * time.Second)
	r.s.powerPeerRound(ctx)
	if got := r.sent(); len(got) != 0 {
		t.Fatalf("offline after a minute: %+v", got)
	}
	r.advance(60 * time.Second)
	r.s.powerPeerRound(ctx)
	got := r.sent()
	want := "Last seen at " + power.Clock(seenAt, time.Local) + ", on battery at 12%. It may have run out or gone to sleep."
	if len(got) != 1 || got[0].Title != "mbp went offline" || got[0].Body != want || got[0].Machine != "mbp" {
		t.Fatalf("got %+v", got)
	}
	r.advance(5 * time.Minute)
	r.s.powerPeerRound(ctx)
	if got := r.sent(); len(got) != 0 {
		t.Fatalf("repeated: %+v", got)
	}

	back := power.Status{Level: 9, Source: power.SourceAC, Charging: true}
	r.peer = &Stats{Hostname: "mbp.local", Power: &back, PowerAlerts: &set}
	r.s.powerPeerRound(ctx)
	got = r.sent()
	if len(got) != 1 || got[0].Title != "mbp is back online" || got[0].Body != "On power, charging from 9%." {
		t.Fatalf("got %+v", got)
	}

	// The hub's page carries the record.
	info := r.s.powerInfoNow()
	if len(info.Peers) != 1 || info.Peers[0].ID != "mbp" || !info.Peers[0].Online {
		t.Fatalf("peers %+v", info.Peers)
	}
}

func TestPowerHubIsQuietAboutAPeerOnPower(t *testing.T) {
	r := newPowerRig(t, "")
	r.s.machines.add(MachineInfo{ID: "desk", URL: "https://desk.tail1234.ts.net:8443"})
	st := power.Status{Level: 100, Source: power.SourceAC}
	set := power.DefaultSettings()
	r.peer = &Stats{Hostname: "desk", Power: &st, PowerAlerts: &set}
	r.s.powerPeerRound(context.Background())
	r.peer = nil
	r.advance(10 * time.Minute)
	r.s.powerPeerRound(context.Background())
	if got := r.sent(); len(got) != 0 {
		t.Fatalf("got %+v", got)
	}
}

// A peer does not deliver: it hands the event to the hub, which does.
func TestPowerPeerForwardsToTheHub(t *testing.T) {
	got := make(chan powerRelay, 1)
	hub := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, req *http.Request) {
		if req.URL.Path != "/api/power/relay" {
			t.Errorf("forwarded to %s", req.URL.Path)
		}
		var rel powerRelay
		_ = json.NewDecoder(req.Body).Decode(&rel)
		got <- rel
		w.WriteHeader(http.StatusNoContent)
	}))
	defer hub.Close()
	r := newPowerRig(t, hub.URL)
	r.s.emitPower(power.Event{Kind: power.KindLow, Level: 20, Minutes: 33, At: r.at})
	select {
	case rel := <-got:
		if rel.Machine != "linux" || rel.Event.Kind != power.KindLow || !rel.Channels.Phone {
			t.Fatalf("relay %+v", rel)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("nothing reached the hub")
	}
	if a := r.sent(); len(a) != 0 {
		t.Fatalf("a peer delivered itself: %+v", a)
	}
}

// The hub's relay renders a peer's event in the one set of words, and honours
// the peer's channel choice.
func TestPowerRelayDeliversWithThePeersChannels(t *testing.T) {
	r := newPowerRig(t, "")
	body := `{"machine":"mbp","name":"mbp.local","event":{"kind":"unplugged","level":64,"minutes":105},"channels":{"phone":true,"telegram":true,"desktop":false}}`
	rec := httptest.NewRecorder()
	r.s.handlePowerRelay(rec, httptest.NewRequest("POST", "/api/power/relay", strings.NewReader(body)))
	if rec.Code != http.StatusNoContent {
		t.Fatalf("status %d", rec.Code)
	}
	deadline := time.Now().Add(2 * time.Second)
	for time.Now().Before(deadline) {
		if info := r.s.powerInfoNow(); len(info.Alerts) == 1 {
			a := info.Alerts[0]
			if a.Title != "mbp is on battery" || a.Desktop {
				t.Fatalf("got %+v", a)
			}
			if got := r.sent(); len(got) != 0 {
				t.Fatalf("desktop got an alert its machine turned off: %+v", got)
			}
			return
		}
		time.Sleep(5 * time.Millisecond)
	}
	t.Fatal("relay never delivered")
}

func TestPowerSettingsPersistAndClamp(t *testing.T) {
	r := newPowerRig(t, "")
	rec := httptest.NewRecorder()
	r.s.handlePower(rec, httptest.NewRequest("PUT", "/api/power", strings.NewReader(`{"low_at":10,"critical_at":10,"stop_at_critical":true}`)))
	var info powerInfo
	_ = json.NewDecoder(rec.Body).Decode(&info)
	if info.Settings.LowAt != 10 || info.Settings.CriticalAt >= 10 || !info.Settings.StopAtCritical {
		t.Fatalf("settings %+v", info.Settings)
	}
	// Untouched fields keep their values (a PUT of three fields is not a reset).
	if !info.Settings.Unplugged || !info.Settings.Phone {
		t.Fatalf("a partial PUT reset the rest: %+v", info.Settings)
	}
	// And a restart reads them back.
	s2 := &Server{cfg: r.s.cfg, mgr: session.NewManager()}
	s2.initPower()
	if s2.power.settings != info.Settings {
		t.Fatalf("not persisted: %+v", s2.power.settings)
	}
}
