package power

import (
	"sort"
	"sync"
	"time"
)

// The hub's view of the fleet's batteries, and the one alert no machine can
// send about itself: that it went quiet. A laptop that ran out cannot say so,
// so the hub remembers each machine's last reading and, when one last seen ON
// BATTERY stops answering for OfflineAfter, says it went offline. A machine
// that was on power when it went quiet is not news (a desktop being restarted,
// a laptop closed at its desk) and stays silent.

// Peer is what the hub last knew about one machine.
type Peer struct {
	ID       string    `json:"id"`
	Name     string    `json:"name"`
	URL      string    `json:"url,omitempty"`
	LastSeen time.Time `json:"last_seen"`
	// Status is its last reading; nil for a machine with no battery.
	Status   *Status  `json:"status,omitempty"`
	Settings Settings `json:"settings"`
	// Online is false once a poll has gone unanswered.
	Online bool `json:"online"`
	// OfflineSent is set once the offline alert has gone out, and is what turns
	// the next answer into "back online".
	OfflineSent bool `json:"offline_sent,omitempty"`
}

// Tracker holds the Peers. Safe for concurrent use.
type Tracker struct {
	mu    sync.Mutex
	peers map[string]*Peer
}

func NewTracker() *Tracker { return &Tracker{peers: map[string]*Peer{}} }

// Seen records an answer from a machine. It returns the "back online" event
// when the machine had been announced offline.
func (t *Tracker) Seen(at time.Time, id, name, url string, st *Status, set Settings) []Event {
	t.mu.Lock()
	defer t.mu.Unlock()
	p := t.peers[id]
	if p == nil {
		p = &Peer{ID: id}
		t.peers[id] = p
	}
	p.Name, p.LastSeen, p.Status, p.Settings, p.Online = name, at, st, set, true
	if url != "" {
		p.URL = url
	}
	if !p.OfflineSent {
		return nil
	}
	p.OfflineSent = false
	ev := Event{Kind: KindOnline, At: at}
	if st != nil {
		ev.Level, ev.Charging, ev.OnBattery = st.Level, st.Charging, st.OnBattery()
		if st.Charging {
			ev.Minutes = st.MinutesToFull
		}
	}
	return []Event{ev}
}

// Missed records a poll a machine did not answer, and returns the offline
// event once it has been silent long enough after being seen on battery.
func (t *Tracker) Missed(at time.Time, id string) []Event {
	t.mu.Lock()
	defer t.mu.Unlock()
	p := t.peers[id]
	if p == nil {
		return nil // never seen: nothing is known about its battery
	}
	p.Online = false
	if p.OfflineSent || p.Status == nil || !p.Status.OnBattery() || !p.Settings.Offline {
		return nil
	}
	if at.Sub(p.LastSeen) < OfflineAfter {
		return nil
	}
	p.OfflineSent = true
	return []Event{{Kind: KindOffline, Level: p.Status.Level, OnBattery: true, At: at, LastSeen: p.LastSeen}}
}

// Get returns a copy of one machine's record.
func (t *Tracker) Get(id string) (Peer, bool) {
	t.mu.Lock()
	defer t.mu.Unlock()
	p, ok := t.peers[id]
	if !ok {
		return Peer{}, false
	}
	return *p, true
}

// Peers returns a copy of every record, by id.
func (t *Tracker) Peers() []Peer {
	t.mu.Lock()
	defer t.mu.Unlock()
	out := make([]Peer, 0, len(t.peers))
	for _, p := range t.peers {
		out = append(out, *p)
	}
	sort.Slice(out, func(i, j int) bool { return out[i].ID < out[j].ID })
	return out
}
