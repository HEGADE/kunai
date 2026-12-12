package power

import (
	"time"
)

// Settings is one machine's power alert policy, persisted to power.json. The
// defaults are the design's: every alert on except "Back on power", low at 20%,
// critical at 5%, nobody's sessions stopped unless asked for, offline watched.
type Settings struct {
	Unplugged  bool `json:"unplugged"`
	Replugged  bool `json:"replugged"`
	Low        bool `json:"low"`
	LowAt      int  `json:"low_at"`
	Critical   bool `json:"critical"`
	CriticalAt int  `json:"critical_at"`
	// StopAtCritical stops the machine's running sessions when the critical
	// alert fires, so nothing is cut off halfway when the battery gives out.
	StopAtCritical bool `json:"stop_at_critical"`
	// Offline asks the hub to say so when this machine goes quiet while it was
	// last seen on battery. The machine itself cannot: it is the one that died.
	Offline bool `json:"offline"`
	// Where alerts go. The hub delivers all three; these say which.
	Phone    bool `json:"phone"`
	Telegram bool `json:"telegram"`
	Desktop  bool `json:"desktop"`
}

// DefaultSettings is what a machine starts with.
func DefaultSettings() Settings {
	return Settings{
		Unplugged: true, Low: true, LowAt: 20, Critical: true, CriticalAt: 5,
		Offline: true, Phone: true, Telegram: true, Desktop: true,
	}
}

// The thresholds the drop-downs offer. A value from anywhere else is moved to
// the nearest offered one, so a hand-edited file cannot set a threshold the
// page cannot show.
var (
	LowChoices      = []int{10, 15, 20, 25, 30, 40, 50}
	CriticalChoices = []int{3, 5, 8, 10}
)

// Clamp makes settings sane: thresholds on the offered scale, and critical
// strictly under low (a critical alert above the low one would fire first and
// make "low" unreachable).
func (s Settings) Clamp() Settings {
	s.LowAt = nearest(LowChoices, s.LowAt)
	s.CriticalAt = nearest(CriticalChoices, s.CriticalAt)
	for s.CriticalAt >= s.LowAt {
		// Walk critical down the offered scale until it is under low; low's
		// smallest choice (10) is above critical's smallest (3), so this ends.
		i := indexOf(CriticalChoices, s.CriticalAt)
		if i <= 0 {
			break
		}
		s.CriticalAt = CriticalChoices[i-1]
	}
	return s
}

func nearest(choices []int, v int) int {
	best := choices[0]
	for _, c := range choices {
		if abs(c-v) < abs(best-v) {
			best = c
		}
	}
	return best
}

func indexOf(xs []int, v int) int {
	for i, x := range xs {
		if x == v {
			return i
		}
	}
	return -1
}

func abs(v int) int {
	if v < 0 {
		return -v
	}
	return v
}

// Event kinds. The wire spells them exactly so.
const (
	KindUnplugged = "unplugged"
	KindReplugged = "replugged"
	KindLow       = "low"
	KindCritical  = "critical"
	KindStopped   = "stopped"
	KindOffline   = "offline"
	KindOnline    = "online"
)

// Event is something worth telling somebody about. It carries the machine's
// state and nothing about any session beyond how many there are: an alert names
// the machine and the battery level, never what a session is doing.
type Event struct {
	Kind      string `json:"kind"`
	Level     int    `json:"level"`
	Charging  bool   `json:"charging,omitempty"`
	OnBattery bool   `json:"on_battery,omitempty"`
	// Minutes is the estimate that matters for the kind: time left on battery,
	// or time to full for a machine back on power. 0 is "not known".
	Minutes int `json:"minutes,omitempty"`
	// Sessions is how many sessions were working when it fired: the number the
	// low and critical alerts offer to stop, or the number that were stopped.
	Sessions int `json:"sessions,omitempty"`
	// Stopping marks a critical alert whose machine is stopping its sessions.
	Stopping bool `json:"stopping,omitempty"`
	// At is when it happened; LastSeen is when an offline machine last answered.
	At       time.Time `json:"at"`
	LastSeen time.Time `json:"last_seen,omitempty"`
}

const (
	// Debounce is how long a change of power source must hold before it is
	// announced, so a cable wiggle is not two alerts.
	Debounce = 20 * time.Second
	// Rearm is how far past a threshold the battery must charge before the same
	// alert can fire again, so a level wobbling at 20/19/20 is one alert.
	Rearm = 5
	// OfflineAfter is how long a machine last seen on battery must stay silent
	// before the hub says it went offline.
	OfflineAfter = 2 * time.Minute
)

// Alerter turns a machine's own readings into events. It is pure: the caller
// supplies the clock, the reading and the session count, so every rule is
// tested without a battery or a sleep.
type Alerter struct {
	reported     string // the source last announced (or first seen)
	pending      string // a different source, waiting out the debounce
	pendingSince time.Time
	lowFired     bool
	critFired    bool
}

// Step applies one reading and returns what to announce. busy is how many
// sessions are working right now.
func (a *Alerter) Step(at time.Time, st Status, set Settings, busy int) []Event {
	var out []Event
	src := st.Source
	if src == "" {
		return nil
	}

	// Re-arm first, on the level alone: charging back past a threshold is what
	// earns the next alert, whether or not it is still plugged in.
	if a.lowFired && st.Level >= set.LowAt+Rearm {
		a.lowFired = false
	}
	if a.critFired && st.Level >= set.CriticalAt+Rearm {
		a.critFired = false
	}

	switch {
	case a.reported == "":
		// The first reading is the baseline, never news: starting kunai on
		// battery is not an unplug.
		a.reported = src
	case src == a.reported:
		a.pending = ""
	default:
		if a.pending != src {
			a.pending, a.pendingSince = src, at
		}
		if at.Sub(a.pendingSince) >= Debounce {
			a.reported, a.pending = src, ""
			ev := Event{Level: st.Level, Charging: st.Charging, OnBattery: st.OnBattery(), At: at}
			if src == SourceBattery {
				ev.Kind, ev.Minutes = KindUnplugged, st.MinutesLeft
				if set.Unplugged {
					out = append(out, ev)
				}
			} else {
				ev.Kind, ev.Minutes = KindReplugged, st.MinutesToFull
				if set.Replugged {
					out = append(out, ev)
				}
			}
		}
	}

	// Low and critical only while the battery is what the machine is running
	// on, and only once the switch to it has been announced, so an unplug at 15%
	// reads "on battery" before "battery at 15%".
	if a.reported != SourceBattery || !st.OnBattery() {
		return out
	}
	base := Event{Level: st.Level, OnBattery: true, Minutes: st.MinutesLeft, Sessions: busy, At: at}
	switch {
	case set.Critical && st.Level <= set.CriticalAt && !a.critFired:
		a.critFired = true
		a.lowFired = true // past critical is past low: one alert, the worse one
		ev := base
		ev.Kind = KindCritical
		ev.Stopping = set.StopAtCritical && busy > 0
		out = append(out, ev)
	case set.Low && st.Level <= set.LowAt && !a.lowFired:
		a.lowFired = true
		ev := base
		ev.Kind = KindLow
		out = append(out, ev)
	}
	return out
}
