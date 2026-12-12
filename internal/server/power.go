package server

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/hegade/kunai/internal/power"
	"github.com/hegade/kunai/internal/telegram"
)

// Power alerts: each machine reads its own battery, and the HUB says so.
//
// Every machine runs the same watcher over its own battery (power.Alerter: the
// debounce, the thresholds, the re-arm), because only the machine can read it
// and only the machine can stop its own sessions at critical. But delivery is
// the hub's job, for the same reason push already is (pushfwd.go): the hub holds
// the phone's subscription, runs the Telegram bot, and is what the desktop app
// asks for alerts. A peer started with -hub-url forwards each event to the hub's
// POST /api/power/relay; a hub or a standalone machine delivers directly.
//
// The one alert no machine can send about itself is that it died. So the hub
// also polls every peer's /api/stats (which carries its battery and its alert
// settings) and, when a machine last seen ON BATTERY stops answering for two
// minutes, sends "went offline" for it (power.Tracker).
//
// An alert names the machine and the battery level, never anything a session is
// doing beyond a count. That keeps it inside the rule every push follows (see
// notify.go): kunai's own state may ride a notification, session content never.

const (
	powerPoll    = 10 * time.Second // the watcher's beat; well inside the 20s debounce
	powerFresh   = 8 * time.Second  // how old a cached reading /api/stats may serve
	powerPeers   = 30 * time.Second // the hub's beat over the fleet
	powerFetch   = 5 * time.Second  // one peer's stats, or it counts as no answer
	powerRecentN = 20               // alerts the hub keeps for the desktop app to show
	// powerStopReason is what a stopped session says pulled it.
	powerStopReason = "the battery ran low"
)

// powerChannels says where one machine's alerts go.
type powerChannels struct {
	Phone    bool `json:"phone"`
	Telegram bool `json:"telegram"`
	Desktop  bool `json:"desktop"`
}

// powerRelay is one event on its way to the hub, and what the hub keeps of it.
type powerRelay struct {
	Machine  string        `json:"machine"` // the machine's id (first label of its tailnet name)
	Name     string        `json:"name"`    // its own short hostname, which the words use
	Event    power.Event   `json:"event"`
	Channels powerChannels `json:"channels"`
}

// powerAlert is a delivered alert: the relay plus its words, its sequence number
// (the desktop app announces what is newer than it has seen) and where it went.
type powerAlert struct {
	ID      int64    `json:"id"`
	Machine string   `json:"machine"`
	Name    string   `json:"name"`
	Kind    string   `json:"kind"`
	Level   int      `json:"level"`
	Title   string   `json:"title"`
	Body    string   `json:"body"`
	At      int64    `json:"at"`      // unix seconds
	SentTo  []string `json:"sent_to"` // "phone", "telegram", "desktop"
	Desktop bool     `json:"desktop"` // whether the desktop app should show it
}

// powerState is everything the power feature keeps.
type powerState struct {
	mu       sync.Mutex
	settings power.Settings
	alerter  power.Alerter
	last     power.Status
	has      bool
	readAt   time.Time

	// The hub's half.
	tracker *power.Tracker
	alerts  []powerAlert // newest last, at most powerRecentN
	nextID  int64

	// Injectable for tests: the battery, the clock, the session counts and
	// the stop, and a peer's stats.
	read  func() (power.Status, bool)
	now   func() time.Time
	host  func() string // this machine's hostname, which the words name it by
	busy  func() int
	stop  func(reason string) int
	fetch func(ctx context.Context, url string) (*Stats, error)
}

func (s *Server) powerPath() string { return filepath.Join(s.cfg.DataDir, "power.json") }

// initPower loads the persisted settings over the defaults (a field missing
// from an older file keeps its default) and readies the hub's tracker.
func (s *Server) initPower() {
	p := &powerState{
		settings: power.DefaultSettings(),
		tracker:  power.NewTracker(),
		read:     power.Read,
		now:      time.Now,
		host:     hostname,
		busy:     s.mgr.BusyCount,
		stop:     s.mgr.StopBusy,
		fetch:    fetchPeerStats,
		nextID:   time.Now().Unix(), // a restart never reuses an id a desktop has seen
	}
	if s.cfg.DataDir != "" {
		if b, err := os.ReadFile(s.powerPath()); err == nil {
			set := power.DefaultSettings()
			if json.Unmarshal(b, &set) == nil {
				p.settings = set.Clamp()
			}
		}
	}
	s.power = p
}

func (s *Server) savePower(set power.Settings) {
	if s.cfg.DataDir == "" {
		return
	}
	b, _ := json.Marshal(set)
	_ = os.WriteFile(s.powerPath(), b, 0o600)
}

func (s *Server) powerSettings() power.Settings {
	s.power.mu.Lock()
	defer s.power.mu.Unlock()
	return s.power.settings
}

// powerReading is the battery as /api/stats reports it: the watcher's last
// reading while fresh, else a new one. Stats are asked for every ten seconds per
// connected client, and on a Mac a reading is a process, so it is shared.
func (s *Server) powerReading() (power.Status, bool) {
	p := s.power
	p.mu.Lock()
	if !p.readAt.IsZero() && p.now().Sub(p.readAt) < powerFresh {
		st, ok := p.last, p.has
		p.mu.Unlock()
		return st, ok
	}
	p.mu.Unlock()
	st, ok := p.read()
	p.mu.Lock()
	p.last, p.has, p.readAt = st, ok, p.now()
	p.mu.Unlock()
	return st, ok
}

// powerLoop is the watcher, and on the hub the fleet watch too.
func (s *Server) powerLoop(ctx context.Context) {
	tick := time.NewTicker(powerPoll)
	defer tick.Stop()
	var peers <-chan time.Time
	if s.cfg.HubURL == "" {
		t := time.NewTicker(powerPeers)
		defer t.Stop()
		peers = t.C
	}
	s.powerTick()
	for {
		select {
		case <-ctx.Done():
			return
		case <-tick.C:
			s.powerTick()
		case <-peers:
			s.powerPeerRound(ctx)
		}
	}
}

// powerTick takes one reading and acts on it. A machine with no battery does
// nothing at all, every tick, for ever: that is the desktop and server case.
func (s *Server) powerTick() {
	p := s.power
	st, ok := p.read()
	busy := 0
	if ok {
		busy = p.busy()
	}
	p.mu.Lock()
	p.last, p.has, p.readAt = st, ok, p.now()
	if !ok {
		p.mu.Unlock()
		return
	}
	evs := p.alerter.Step(p.now(), st, p.settings, busy)
	p.mu.Unlock()

	for _, ev := range evs {
		s.emitPower(ev)
		if ev.Kind == power.KindCritical && ev.Stopping {
			// The alert went first, so the phone hears "stopping" before the
			// sessions go quiet, and the stop is the same one the Stop button
			// makes, with the battery named as the reason.
			n := p.stop(powerStopReason)
			log.Printf("power: battery at %d%%, stopped %d session(s)", st.Level, n)
		}
	}
}

// selfPowerID is this machine's id as the fleet knows it.
func (s *Server) selfPowerID() string {
	if self, ok := selfMachine(s.cfg.PublicURL); ok && self.ID != "" {
		return self.ID
	}
	return strings.ToLower(s.selfPowerName())
}

// selfPowerName is the name this machine's alerts use.
func (s *Server) selfPowerName() string {
	if s.power != nil && s.power.host != nil {
		return shortHost(s.power.host())
	}
	return shortHost(hostname())
}

func hostname() string {
	h, _ := os.Hostname()
	return h
}

// shortHost is the name an alert uses: the machine's own hostname up to its
// first dot ("subrahmanyas-MacBook-Pro.local" says "subrahmanyas-MacBook-Pro").
// For this computer that is its label, never "This Mac": the phone does not
// know which Mac that is.
func shortHost(h string) string {
	h, _, _ = strings.Cut(strings.TrimSpace(h), ".")
	if h == "" {
		return "kunai"
	}
	return h
}

// emitPower sends one of this machine's own events on its way: to the hub when
// this is a peer, straight out when it is the hub.
func (s *Server) emitPower(ev power.Event) {
	set := s.powerSettings()
	r := powerRelay{
		Machine:  s.selfPowerID(),
		Name:     s.selfPowerName(),
		Event:    ev,
		Channels: powerChannels{Phone: set.Phone, Telegram: set.Telegram, Desktop: set.Desktop},
	}
	if origin := normalizeOrigin(s.cfg.HubURL); origin != "" {
		go s.forwardPower(origin, r)
		return
	}
	s.deliverPower(r)
}

// forwardPower posts an event to the hub, retrying briefly: a power event is
// rarer and more worth delivering than a turn's wake-up, and the network is
// often what is changing at the moment a laptop is unplugged.
func (s *Server) forwardPower(origin string, r powerRelay) {
	payload, _ := json.Marshal(r)
	client := &http.Client{Timeout: powerFetch}
	for attempt, wait := 0, 2*time.Second; attempt < 3; attempt, wait = attempt+1, wait*4 {
		resp, err := client.Post(origin+"/api/power/relay", "application/json", bytes.NewReader(payload))
		if err == nil {
			_ = resp.Body.Close()
			if resp.StatusCode < 300 {
				return
			}
			err = fmt.Errorf("hub answered %s", resp.Status)
		}
		log.Printf("power: forward %s to hub: %v", r.Event.Kind, err)
		time.Sleep(wait)
	}
}

// deliverPower (hub) sends an alert to every channel its machine chose, and
// keeps it for the desktop app and the Power page's "sent at" note.
func (s *Server) deliverPower(r powerRelay) {
	title, body := power.Text(r.Name, r.Event, time.Local)
	if title == "" {
		return
	}
	var sent []string
	if r.Channels.Phone && s.push != nil && s.push.Count() > 0 {
		s.push.Notify(title, body)
		sent = append(sent, "phone")
	}
	if r.Channels.Telegram && s.tgBot != nil {
		var kb *telegram.InlineKeyboard
		ev := r.Event
		if ev.Sessions > 0 && (ev.Kind == power.KindLow || (ev.Kind == power.KindCritical && !ev.Stopping)) {
			kb = telegram.PowerStopKeyboard(power.StopLabel(ev.Sessions), r.Machine)
		}
		ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
		if s.tgBot.Broadcast(ctx, title+"\n"+body, kb) > 0 {
			sent = append(sent, "telegram")
		}
		cancel()
	}
	if r.Channels.Desktop {
		sent = append(sent, "desktop")
	}

	p := s.power
	p.mu.Lock()
	p.nextID++
	a := powerAlert{
		ID: p.nextID, Machine: r.Machine, Name: r.Name, Kind: r.Event.Kind, Level: r.Event.Level,
		Title: title, Body: body, At: r.Event.At.Unix(), SentTo: sent, Desktop: r.Channels.Desktop,
	}
	if r.Event.At.IsZero() {
		a.At = p.now().Unix()
	}
	p.alerts = append(p.alerts, a)
	if len(p.alerts) > powerRecentN {
		p.alerts = p.alerts[len(p.alerts)-powerRecentN:]
	}
	p.mu.Unlock()
	log.Printf("power: %s (%s) sent to %v", title, r.Machine, sent)
	if r.Channels.Desktop && s.fleet != nil {
		s.fleet.alert(a)
	}
}

// --- the hub's fleet watch ---

// powerPeerTargets is every other machine the hub knows: registered and
// discovered, plus any it is still tracking after discovery forgot it (a dead
// laptop drops out of discovery, which is exactly when it is worth watching).
func (s *Server) powerPeerTargets() []MachineInfo {
	selfID := s.selfPowerID()
	ignored := s.machines.ignored()
	seen := map[string]bool{selfID: true}
	var out []MachineInfo
	add := func(m MachineInfo) {
		if m.ID == "" || m.URL == "" || seen[m.ID] || ignored[m.ID] {
			return
		}
		seen[m.ID] = true
		out = append(out, m)
	}
	for _, m := range s.machines.list() {
		add(m)
	}
	for _, m := range s.discoverCached() {
		add(m)
	}
	for _, p := range s.power.tracker.Peers() {
		add(MachineInfo{ID: p.ID, Label: p.Name, URL: p.URL})
	}
	return out
}

// powerPeerRound asks every peer for its stats once.
func (s *Server) powerPeerRound(ctx context.Context) {
	targets := s.powerPeerTargets()
	var wg sync.WaitGroup
	for _, m := range targets {
		wg.Add(1)
		go func(m MachineInfo) {
			defer wg.Done()
			s.powerPeerOnce(ctx, m)
		}(m)
	}
	wg.Wait()
}

func (s *Server) powerPeerOnce(ctx context.Context, m MachineInfo) {
	p := s.power
	fctx, cancel := context.WithTimeout(ctx, powerFetch)
	st, err := p.fetch(fctx, m.URL)
	cancel()
	at := p.now()
	var evs []power.Event
	var name string
	var set power.Settings
	if err != nil || st == nil {
		evs = p.tracker.Missed(at, m.ID)
		rec, _ := p.tracker.Get(m.ID)
		name, set = rec.Name, rec.Settings
	} else {
		name = shortHost(st.Hostname)
		set = power.DefaultSettings()
		if st.PowerAlerts != nil {
			set = *st.PowerAlerts
		}
		evs = p.tracker.Seen(at, m.ID, name, m.URL, st.Power, set)
	}
	if name == "" {
		name = m.Label
	}
	for _, ev := range evs {
		s.deliverPower(powerRelay{
			Machine: m.ID, Name: name, Event: ev,
			Channels: powerChannels{Phone: set.Phone, Telegram: set.Telegram, Desktop: set.Desktop},
		})
	}
}

// fetchPeerStats reads a peer's /api/stats, which is already a route one kunai
// may call on another (machineRoutes).
func fetchPeerStats(ctx context.Context, url string) (*Stats, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, strings.TrimRight(url, "/")+"/api/stats", nil)
	if err != nil {
		return nil, err
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("%s", resp.Status)
	}
	var st Stats
	if err := json.NewDecoder(resp.Body).Decode(&st); err != nil {
		return nil, err
	}
	return &st, nil
}

// --- stopping, from a button on the alert ---

// stopForPower stops this machine's working sessions and says so through the
// ordinary alert path.
func (s *Server) stopForPower() int {
	n := s.power.stop(powerStopReason)
	if n > 0 {
		st, _ := s.powerReading()
		s.emitPower(power.Event{Kind: power.KindStopped, Sessions: n, Level: st.Level, At: s.power.now()})
	}
	return n
}

// powerStopMachine is the Telegram button: stop here, or ask the machine the
// alert was about to stop its own.
func (s *Server) powerStopMachine(ctx context.Context, id string) (int, error) {
	if id == s.selfPowerID() {
		return s.stopForPower(), nil
	}
	url := ""
	if rec, ok := s.power.tracker.Get(id); ok {
		url = rec.URL
	}
	if url == "" {
		for _, m := range s.powerPeerTargets() {
			if m.ID == id {
				url = m.URL
			}
		}
	}
	if url == "" {
		return 0, fmt.Errorf("unknown machine %q", id)
	}
	ctx, cancel := context.WithTimeout(ctx, 10*time.Second)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, strings.TrimRight(url, "/")+"/api/power/stop", nil)
	if err != nil {
		return 0, err
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return 0, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return 0, fmt.Errorf("%s answered %s", id, resp.Status)
	}
	var out struct {
		Stopped int `json:"stopped"`
	}
	err = json.NewDecoder(resp.Body).Decode(&out)
	return out.Stopped, err
}

// --- REST ---

// powerInfo is GET /api/power: this machine's battery and settings, and on the
// hub what it knows of the fleet and the alerts it has sent.
type powerInfo struct {
	Machine  string         `json:"machine"`
	Name     string         `json:"name"`
	Battery  bool           `json:"battery"`
	Status   *power.Status  `json:"status,omitempty"`
	Settings power.Settings `json:"settings"`
	Hub      bool           `json:"hub"`
	// Delivery, as the HUB can reach it: subscribed phones and paired chats.
	// Only the hub can count them; a peer's page reads the hub's.
	Phones      int  `json:"phones"`
	Chats       int  `json:"chats"`
	TelegramBot bool `json:"telegram_bot"`
	// The hub's view: every other machine's last reading and when it was heard
	// from, and the alerts it has sent, oldest first.
	Peers  []power.Peer `json:"peers,omitempty"`
	Alerts []powerAlert `json:"alerts,omitempty"`
}

func (s *Server) powerInfoNow() powerInfo {
	st, ok := s.powerReading()
	info := powerInfo{
		Machine:  s.selfPowerID(),
		Name:     s.selfPowerName(),
		Battery:  ok,
		Settings: s.powerSettings(),
		Hub:      s.cfg.HubURL == "",
	}
	if ok {
		info.Status = &st
	}
	if info.Hub {
		if s.push != nil {
			info.Phones = s.push.Count()
		}
		if s.tgBot != nil {
			info.Chats, info.TelegramBot = s.tgBot.Ready()
		}
		info.Peers = s.power.tracker.Peers()
		s.power.mu.Lock()
		info.Alerts = append([]powerAlert(nil), s.power.alerts...)
		s.power.mu.Unlock()
	}
	return info
}

func (s *Server) handlePower(w http.ResponseWriter, r *http.Request) {
	if r.Method == http.MethodPut {
		set := s.powerSettings()
		if err := json.NewDecoder(r.Body).Decode(&set); err != nil {
			writeErr(w, http.StatusBadRequest, "invalid body")
			return
		}
		set = set.Clamp()
		s.power.mu.Lock()
		s.power.settings = set
		s.power.mu.Unlock()
		s.savePower(set)
	}
	writeJSON(w, http.StatusOK, s.powerInfoNow())
}

// handlePowerRelay (hub) delivers a peer's event.
func (s *Server) handlePowerRelay(w http.ResponseWriter, r *http.Request) {
	var rel powerRelay
	if err := json.NewDecoder(r.Body).Decode(&rel); err != nil || rel.Event.Kind == "" {
		writeErr(w, http.StatusBadRequest, "invalid body")
		return
	}
	rel.Name = shortHost(rel.Name)
	if rel.Machine == "" {
		rel.Machine = strings.ToLower(rel.Name)
	}
	// Answered before delivering: Telegram and Web Push can each take seconds,
	// and a peer that timed out waiting would send the same alert again.
	go s.deliverPower(rel)
	w.WriteHeader(http.StatusNoContent)
}

// handlePowerStop stops this machine's working sessions: the Telegram button,
// arriving from the hub.
func (s *Server) handlePowerStop(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, map[string]int{"stopped": s.stopForPower()})
}
