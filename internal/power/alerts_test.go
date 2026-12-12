package power

import (
	"testing"
	"time"
)

var t0 = time.Date(2026, 12, 12, 15, 15, 0, 0, time.UTC)

func onAC(level int) Status { return Status{Level: level, Source: SourceAC, Charging: true} }
func onBat(level, left int) Status {
	return Status{Level: level, Source: SourceBattery, MinutesLeft: left}
}

func kinds(evs []Event) []string {
	out := []string{}
	for _, e := range evs {
		out = append(out, e.Kind)
	}
	return out
}

func eq(a, b []string) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

func TestFirstReadingIsABaselineNotNews(t *testing.T) {
	var a Alerter
	set := DefaultSettings()
	if evs := a.Step(t0, onBat(64, 105), set, 0); len(evs) != 0 {
		t.Fatalf("starting on battery announced %v", kinds(evs))
	}
}

// An unplug is announced only once it has held for the debounce, so a wiggle
// (out and back inside 20 seconds) is no alert at all.
func TestUnplugWaitsOutTheDebounce(t *testing.T) {
	var a Alerter
	set := DefaultSettings()
	a.Step(t0, onAC(64), set, 0)
	if evs := a.Step(t0.Add(10*time.Second), onBat(64, 105), set, 0); len(evs) != 0 {
		t.Fatalf("announced before the debounce: %v", kinds(evs))
	}
	if evs := a.Step(t0.Add(15*time.Second), onAC(64), set, 0); len(evs) != 0 {
		t.Fatalf("a wiggle was announced: %v", kinds(evs))
	}
	// A real unplug: out, and still out 20 seconds later.
	a.Step(t0.Add(30*time.Second), onBat(64, 105), set, 0)
	evs := a.Step(t0.Add(50*time.Second), onBat(64, 105), set, 0)
	if !eq(kinds(evs), []string{KindUnplugged}) || evs[0].Minutes != 105 || evs[0].Level != 64 {
		t.Fatalf("got %+v", evs)
	}
	// And only once.
	if evs := a.Step(t0.Add(60*time.Second), onBat(63, 100), set, 0); len(evs) != 0 {
		t.Fatalf("unplug repeated: %v", kinds(evs))
	}
}

func TestBackOnPowerIsOffByDefault(t *testing.T) {
	var a Alerter
	set := DefaultSettings()
	a.Step(t0, onBat(41, 60), set, 0)
	a.Step(t0.Add(time.Second), onAC(41), set, 0)
	if evs := a.Step(t0.Add(30*time.Second), onAC(41), set, 0); len(evs) != 0 {
		t.Fatalf("back on power announced while off: %v", kinds(evs))
	}
	set.Replugged = true
	var b Alerter
	b.Step(t0, onBat(41, 60), set, 0)
	b.Step(t0.Add(time.Second), Status{Level: 41, Source: SourceAC, Charging: true, MinutesToFull: 70}, set, 0)
	evs := b.Step(t0.Add(30*time.Second), Status{Level: 41, Source: SourceAC, Charging: true, MinutesToFull: 70}, set, 0)
	if !eq(kinds(evs), []string{KindReplugged}) || evs[0].Minutes != 70 || !evs[0].Charging {
		t.Fatalf("got %+v", evs)
	}
}

// Low fires once per discharge and re-arms only after charging 5 points past
// the threshold: a level wobbling at 20/19/20 is one alert.
func TestLowFiresOnceAndRearmsPastTheThreshold(t *testing.T) {
	var a Alerter
	set := DefaultSettings()
	at := t0
	step := func(s Status) []string {
		at = at.Add(time.Minute)
		return kinds(a.Step(at, s, set, 2))
	}
	step(onBat(22, 40))
	if got := step(onBat(20, 33)); !eq(got, []string{KindLow}) {
		t.Fatalf("at 20%%: %v", got)
	}
	for _, lvl := range []int{19, 20, 19, 21} {
		if got := step(onBat(lvl, 30)); len(got) != 0 {
			t.Fatalf("flapped at %d%%: %v", lvl, got)
		}
	}
	// Charged to 24 (not enough), back down: still nothing.
	step(onAC(24))
	step(onAC(24))
	step(onAC(24))
	step(onBat(24, 40))
	step(onBat(24, 40))
	if got := step(onBat(20, 33)); len(got) != 0 {
		t.Fatalf("re-armed below 25%%: %v", got)
	}
	// Charged to 25: armed again.
	step(onAC(25))
	step(onAC(25))
	step(onBat(25, 40))
	step(onBat(25, 40))
	if got := step(onBat(20, 33)); !eq(got, []string{KindLow}) {
		t.Fatalf("did not re-arm at 25%%: %v", got)
	}
}

func TestLowCarriesTheSessionCountAndTimeLeft(t *testing.T) {
	var a Alerter
	set := DefaultSettings()
	a.Step(t0, onBat(21, 35), set, 2)
	evs := a.Step(t0.Add(time.Minute), onBat(20, 33), set, 2)
	if len(evs) != 1 || evs[0].Sessions != 2 || evs[0].Minutes != 33 || evs[0].Level != 20 {
		t.Fatalf("got %+v", evs)
	}
}

// Dropping straight past both thresholds is ONE alert, the worse one, and low
// does not follow it.
func TestCriticalSupersedesLow(t *testing.T) {
	set := DefaultSettings()
	var a2 Alerter
	a2.Step(t0, onBat(30, 60), set, 0)
	evs := a2.Step(t0.Add(time.Minute), onBat(4, 8), set, 0)
	if !eq(kinds(evs), []string{KindCritical}) {
		t.Fatalf("got %v", kinds(evs))
	}
	if evs := a2.Step(t0.Add(2*time.Minute), onBat(4, 7), set, 0); len(evs) != 0 {
		t.Fatalf("followed by %v", kinds(evs))
	}
}

func TestStopAtCriticalOnlyWhenAskedAndSomethingRuns(t *testing.T) {
	set := DefaultSettings()
	var a Alerter
	a.Step(t0, onBat(6, 10), set, 2)
	if evs := a.Step(t0.Add(time.Minute), onBat(5, 8), set, 2); len(evs) != 1 || evs[0].Stopping {
		t.Fatalf("stopped with the switch off: %+v", evs)
	}
	set.StopAtCritical = true
	var b Alerter
	b.Step(t0, onBat(6, 10), set, 2)
	evs := b.Step(t0.Add(time.Minute), onBat(5, 8), set, 2)
	if len(evs) != 1 || !evs[0].Stopping || evs[0].Sessions != 2 {
		t.Fatalf("got %+v", evs)
	}
	// Nothing running: nothing to stop, so the plain critical alert.
	var c Alerter
	c.Step(t0, onBat(6, 10), set, 0)
	if evs := c.Step(t0.Add(time.Minute), onBat(5, 8), set, 0); len(evs) != 1 || evs[0].Stopping {
		t.Fatalf("got %+v", evs)
	}
}

// An unplug at 15% says "on battery" first, then "battery at 15%", in one
// step, once the debounce has passed: never the low alert ahead of the unplug.
func TestUnplugBelowLowAnnouncesTheUnplugFirst(t *testing.T) {
	var a Alerter
	set := DefaultSettings()
	a.Step(t0, onAC(15), set, 0)
	if evs := a.Step(t0.Add(5*time.Second), onBat(15, 25), set, 0); len(evs) != 0 {
		t.Fatalf("got %v before the debounce", kinds(evs))
	}
	evs := a.Step(t0.Add(30*time.Second), onBat(15, 25), set, 0)
	if !eq(kinds(evs), []string{KindUnplugged, KindLow}) {
		t.Fatalf("got %v", kinds(evs))
	}
}

func TestClampKeepsCriticalUnderLow(t *testing.T) {
	s := Settings{LowAt: 10, CriticalAt: 10}.Clamp()
	if s.CriticalAt >= s.LowAt {
		t.Fatalf("critical %d not under low %d", s.CriticalAt, s.LowAt)
	}
	s = Settings{LowAt: 22, CriticalAt: 4}.Clamp()
	if s.LowAt != 20 || s.CriticalAt != 3 && s.CriticalAt != 5 {
		t.Fatalf("off-scale values not snapped: %+v", s)
	}
}

// --- the hub's offline watch ---

func TestOfflineOnlyAfterBatteryAndTwoMinutes(t *testing.T) {
	tr := NewTracker()
	set := DefaultSettings()
	st := onBat(12, 20)
	tr.Seen(t0, "linux", "linux", "https://linux", &st, set)
	if evs := tr.Missed(t0.Add(90*time.Second), "linux"); len(evs) != 0 {
		t.Fatalf("offline before two minutes: %v", kinds(evs))
	}
	evs := tr.Missed(t0.Add(2*time.Minute), "linux")
	if !eq(kinds(evs), []string{KindOffline}) || evs[0].Level != 12 || !evs[0].LastSeen.Equal(t0) {
		t.Fatalf("got %+v", evs)
	}
	if evs := tr.Missed(t0.Add(3*time.Minute), "linux"); len(evs) != 0 {
		t.Fatalf("offline repeated: %v", kinds(evs))
	}
	back := Status{Level: 9, Source: SourceAC, Charging: true}
	evs = tr.Seen(t0.Add(30*time.Minute), "linux", "linux", "", &back, set)
	if !eq(kinds(evs), []string{KindOnline}) || evs[0].Level != 9 || !evs[0].Charging {
		t.Fatalf("got %+v", evs)
	}
	if p, _ := tr.Get("linux"); p.URL != "https://linux" || !p.Online {
		t.Fatalf("record lost its url or state: %+v", p)
	}
}

func TestOfflineOnPowerIsNotNews(t *testing.T) {
	tr := NewTracker()
	st := onAC(80)
	tr.Seen(t0, "linux", "linux", "", &st, DefaultSettings())
	if evs := tr.Missed(t0.Add(10*time.Minute), "linux"); len(evs) != 0 {
		t.Fatalf("a machine on power going quiet alerted: %v", kinds(evs))
	}
	// No battery at all: nothing.
	tr.Seen(t0, "server", "server", "", nil, DefaultSettings())
	if evs := tr.Missed(t0.Add(10*time.Minute), "server"); len(evs) != 0 {
		t.Fatalf("a server going quiet alerted: %v", kinds(evs))
	}
	// Switched off by its owner.
	set := DefaultSettings()
	set.Offline = false
	bat := onBat(30, 60)
	tr.Seen(t0, "mac", "mac", "", &bat, set)
	if evs := tr.Missed(t0.Add(10*time.Minute), "mac"); len(evs) != 0 {
		t.Fatalf("offline alert sent while switched off: %v", kinds(evs))
	}
	// Never seen: nothing known.
	if evs := tr.Missed(t0, "ghost"); len(evs) != 0 {
		t.Fatalf("unknown machine alerted: %v", kinds(evs))
	}
}

// --- the words ---

func TestEveryAlertWordForWord(t *testing.T) {
	loc := time.UTC
	seen := time.Date(2026, 12, 12, 16, 42, 0, 0, time.UTC)
	cases := []struct {
		e           Event
		title, body string
	}{
		{Event{Kind: KindUnplugged, Level: 64, Minutes: 105}, "linux is on battery", "Unplugged from power with 64% left, about 1\u00a0h\u00a045\u00a0min."},
		{Event{Kind: KindReplugged, Level: 41, Charging: true, Minutes: 70}, "linux is back on power", "Charging from 41%, full in about 1\u00a0h\u00a010\u00a0min."},
		{Event{Kind: KindLow, Level: 20, Minutes: 33, Sessions: 2}, "linux battery at 20%", "About 33\u00a0min left on battery. Plug it in to keep its 2 sessions running."},
		{Event{Kind: KindLow, Level: 20, Minutes: 33}, "linux battery at 20%", "About 33\u00a0min left on battery."},
		{Event{Kind: KindCritical, Level: 5, Sessions: 2, Stopping: true}, "linux battery at 5%", "Stopping its 2 sessions now, so no edit is cut off halfway."},
		{Event{Kind: KindCritical, Level: 5, Minutes: 8}, "linux battery at 5%", "About 8\u00a0min left. Plug it in now."},
		{Event{Kind: KindStopped, Sessions: 2}, "Stopped 2 sessions on linux", "Reopen them from Recent once it has power."},
		{Event{Kind: KindOffline, Level: 12, LastSeen: seen}, "linux went offline", "Last seen at 16:42, on battery at 12%. It may have run out or gone to sleep."},
		{Event{Kind: KindOnline, Level: 9, Charging: true}, "linux is back online", "On power, charging from 9%."},
	}
	for _, c := range cases {
		title, body := Text("linux", c.e, loc)
		if title != c.title || body != c.body {
			t.Errorf("%s:\n got %q / %q\nwant %q / %q", c.e.Kind, title, body, c.title, c.body)
		}
	}
	if got := StopLabel(2); got != "Stop 2 sessions" {
		t.Errorf("button %q", got)
	}
	if got := Duration(120); got != "2\u00a0h" {
		t.Errorf("duration %q", got)
	}
}
