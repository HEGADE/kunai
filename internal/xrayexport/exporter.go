package xrayexport

// The exporter: the user's choice, the queue, and the one request a minute.
//
// Everything it persists is one small file, <dataDir>/xray-export.json: the
// choice, the project key, the hashing secret, and a two-number cursor per
// transcript. It is written when something in it changed and at most once a
// minute, never per event. Events themselves live only in memory between the
// scan that read them and the request that sends them; a restart in that
// window loses at most a minute of them, which is the trade for never writing
// an event to disk.

import (
	"bytes"
	"compress/gzip"
	"context"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/hegade/kunai/internal/usagestats"
)

// Modes.
const (
	ModeOff     = "off"
	ModeLocal   = "local"
	ModePostHog = "posthog"
)

// DefaultHost is PostHog's US cloud.
const DefaultHost = "https://us.i.posthog.com"

// Limits on the queue and the request.
var (
	sendEvery   = time.Minute // at most one request this often
	maxBatch    = 5000        // events in one request
	maxQueue    = 20000       // events held in memory; past it the oldest go
	maxHeld     = 2000        // calls waiting on a tool result, all sessions
	maxBackoff  = 30 * time.Minute
	saveEvery   = time.Minute
	httpTimeout = 30 * time.Second
)

// cursor is one transcript's place: B is the call count when export was turned
// on (calls before it are history, sent only by the button), N how many have
// been queued in all.
type cursor struct {
	B int `json:"b"`
	N int `json:"n"`
}

type stateFile struct {
	Mode         string             `json:"mode"`
	Host         string             `json:"host,omitempty"`
	Key          string             `json:"key,omitempty"`
	ProjectNames bool               `json:"project_names,omitempty"`
	HashTargets  bool               `json:"hash_targets"`
	Secret       string             `json:"secret"`
	Sent         int64              `json:"sent,omitempty"`
	LastSentAt   int64              `json:"last_sent_at,omitempty"`
	Cursors      map[string]*cursor `json:"cursors,omitempty"`
}

// Status is what the settings screen shows.
type Status struct {
	Mode            string         `json:"mode"`
	Host            string         `json:"host"`
	KeySet          bool           `json:"key_set"`
	KeyHint         string         `json:"key_hint,omitempty"`
	ProjectNames    bool           `json:"project_names"`
	HashTargets     bool           `json:"hash_targets"`
	Sample          map[string]any `json:"sample"`
	Sent            int64          `json:"sent"`
	Pending         int            `json:"pending"`
	Dropped         int64          `json:"dropped,omitempty"`
	LastSentAt      int64          `json:"last_sent_at,omitempty"`
	LastError       string         `json:"last_error,omitempty"`
	BackfillRunning bool           `json:"backfill_running"`
	BackfillDone    bool           `json:"backfill_done,omitempty"`
}

// Update is a change from the settings screen. A nil field is left alone; an
// empty key keeps the stored one.
type Update struct {
	Mode         *string `json:"mode"`
	Host         *string `json:"host"`
	Key          *string `json:"key"`
	ProjectNames *bool   `json:"project_names"`
	HashTargets  *bool   `json:"hash_targets"`
}

type event struct {
	// UUID is derived from the session and the call, so an event sent twice
	// (history re-sent after a restart cut it short) is the same event to
	// PostHog, which keeps one.
	UUID       string         `json:"uuid"`
	Event      string         `json:"event"`
	DistinctID string         `json:"distinct_id"`
	Timestamp  string         `json:"timestamp,omitempty"`
	Properties map[string]any `json:"properties"`
	session    string         // the transcript it came from, for history's cursor
}

type heldCall struct {
	m    usagestats.Meta
	c    *usagestats.Call
	seen time.Time
}

// Exporter is the whole of it. It implements usagestats.CallSink.
type Exporter struct {
	path   string
	env    Env
	src    *usagestats.Collector
	client *http.Client

	mu       sync.Mutex
	st       stateFile
	dirty    bool
	saved    time.Time
	live     []event
	hist     []event
	held     map[string]map[string]*usagestats.Call // session -> tool id -> call
	heldList map[*usagestats.Call]heldCall
	dropped  int64
	lastErr  string
	backoff  time.Duration
	nextSend time.Time
	wake     chan struct{}

	histLeft map[string]int // history events queued but not yet sent, per transcript

	backfilling bool
	backfilled  bool
	stopFill    bool

	sample   map[string]any
	sampleAt time.Time
}

// New loads the saved choice (off when there is none).
func New(dataDir string, env Env, src *usagestats.Collector) *Exporter {
	e := &Exporter{env: env, src: src, client: &http.Client{Timeout: httpTimeout},
		held: map[string]map[string]*usagestats.Call{}, heldList: map[*usagestats.Call]heldCall{},
		histLeft: map[string]int{},
		wake:     make(chan struct{}, 1)}
	e.st = stateFile{Mode: ModeOff, HashTargets: true}
	if dataDir != "" {
		e.path = filepath.Join(dataDir, "xray-export.json")
		if b, err := os.ReadFile(e.path); err == nil {
			_ = json.Unmarshal(b, &e.st)
		}
	}
	if e.st.Mode == "" {
		e.st.Mode = ModeOff
	}
	if e.st.Secret == "" {
		var b [32]byte
		_, _ = rand.Read(b[:])
		e.st.Secret = hex.EncodeToString(b[:])
		// Not saved yet: a machine that never turns export on never writes
		// the file at all.
	}
	if e.st.Cursors == nil {
		e.st.Cursors = map[string]*cursor{}
	}
	return e
}

func (e *Exporter) hasher() hasher {
	b, _ := hex.DecodeString(e.st.Secret)
	return hasher(b)
}

func (e *Exporter) opts() Options {
	return Options{ProjectNames: e.st.ProjectNames, HashTargets: e.st.HashTargets}
}

func (e *Exporter) sending() bool {
	return e.st.Mode == ModePostHog && e.st.Key != ""
}

// Wants is part of usagestats.CallSink.
func (e *Exporter) Wants() bool {
	e.mu.Lock()
	defer e.mu.Unlock()
	return e.sending()
}

// Held is part of usagestats.CallSink.
func (e *Exporter) Held(session string) map[string]*usagestats.Call {
	e.mu.Lock()
	defer e.mu.Unlock()
	h := e.held[session]
	delete(e.held, session)
	return h
}

// Calls is part of usagestats.CallSink: queue what a scan read.
func (e *Exporter) Calls(m usagestats.Meta, held map[string]*usagestats.Call, calls []*usagestats.Call) {
	e.mu.Lock()
	defer e.mu.Unlock()
	if !e.sending() {
		return
	}
	cur := e.st.Cursors[m.Session]
	if cur == nil {
		// A transcript first seen after export was turned on: all of it is
		// new, none of it history.
		cur = &cursor{}
		if len(calls) > 0 {
			cur.B = 0
			cur.N = calls[0].Index
		}
		e.st.Cursors[m.Session] = cur
	}
	// A call whose tool result has not been read yet waits for the next scan,
	// unless it has waited long enough that the result is not coming.
	waiting := map[*usagestats.Call]bool{}
	for _, c := range held {
		waiting[c] = true
	}
	for _, c := range calls {
		if c.Index < cur.N || c.Index < cur.B {
			continue
		}
		if waiting[c] {
			e.heldList[c] = heldCall{m: m, c: c, seen: time.Now()}
			continue
		}
		e.queue(m, c, false)
	}
	// Calls held from an earlier scan that are now complete.
	for c, hc := range e.heldList {
		if hc.m.Session != m.Session {
			continue
		}
		if !waiting[c] || time.Since(hc.seen) > 10*time.Minute {
			delete(e.heldList, c)
			e.queue(hc.m, c, false)
		}
	}
	if len(held) > 0 {
		e.held[m.Session] = held
	}
	for len(e.heldList) > maxHeld {
		for c, hc := range e.heldList {
			delete(e.heldList, c)
			e.queue(hc.m, c, false)
			break
		}
	}
	if len(calls) > 0 {
		last := calls[len(calls)-1].Index + 1
		if last > cur.N {
			cur.N = last
			e.dirty = true
		}
	}
}

// queue adds an event; the caller holds the lock.
func (e *Exporter) queue(m usagestats.Meta, c *usagestats.Call, hist bool) {
	h := e.hasher()
	ev := event{UUID: eventUUID(h, m.Session, c.Index), Event: EventName, DistinctID: h.sum(e.env.Machine),
		Timestamp: Timestamp(c), Properties: Build(h, e.opts(), e.env, m, c), session: m.Session}
	ev.Properties["distinct_id"] = ev.DistinctID
	if hist {
		e.hist = append(e.hist, ev)
		e.histLeft[m.Session]++
	} else {
		e.live = append(e.live, ev)
		if len(e.live) > maxQueue {
			n := len(e.live) - maxQueue
			e.live = e.live[n:]
			e.dropped += int64(n)
		}
	}
	select {
	case e.wake <- struct{}{}:
	default:
	}
}

// Status reports the choice and how sending is going.
func (e *Exporter) Status() Status {
	sample := e.Sample()
	e.mu.Lock()
	defer e.mu.Unlock()
	host := e.st.Host
	if host == "" {
		host = DefaultHost
	}
	st := Status{
		Mode: e.st.Mode, Host: host, KeySet: e.st.Key != "", ProjectNames: e.st.ProjectNames,
		HashTargets: e.st.HashTargets, Sample: sample, Sent: e.st.Sent,
		Pending: len(e.live) + len(e.hist) + len(e.heldList), Dropped: e.dropped,
		LastSentAt: e.st.LastSentAt, LastError: e.lastErr,
		BackfillRunning: e.backfilling, BackfillDone: e.backfilled,
	}
	if k := e.st.Key; k != "" {
		if len(k) > 10 {
			st.KeyHint = k[:4] + "..." + k[len(k)-4:]
		} else {
			st.KeyHint = "set"
		}
	}
	return st
}

// Sample is a real event built from this machine's latest call, exactly as it
// would be sent under the current choices.
func (e *Exporter) Sample() map[string]any {
	e.mu.Lock()
	if e.sample != nil && time.Since(e.sampleAt) < time.Minute {
		s := e.sample
		e.mu.Unlock()
		return s
	}
	e.mu.Unlock()
	if e.src == nil {
		return nil
	}
	m, c, ok := e.src.LatestCall(64 << 20)
	if !ok {
		return nil
	}
	e.mu.Lock()
	defer e.mu.Unlock()
	h := e.hasher()
	props := Build(h, e.opts(), e.env, m, c)
	props["distinct_id"] = h.sum(e.env.Machine)
	ev := map[string]any{
		"event":      EventName,
		"timestamp":  Timestamp(c),
		"properties": props,
	}
	e.sample, e.sampleAt = ev, time.Now()
	return ev
}

// Apply changes the choice.
func (e *Exporter) Apply(u Update) error {
	e.mu.Lock()
	wasSending := e.sending()
	if u.Mode != nil {
		switch *u.Mode {
		case ModeOff, ModeLocal, ModePostHog:
			e.st.Mode = *u.Mode
		default:
			e.mu.Unlock()
			return fmt.Errorf("mode must be off, local or posthog")
		}
	}
	if u.Host != nil {
		h := strings.TrimRight(strings.TrimSpace(*u.Host), "/")
		if h != "" && !strings.HasPrefix(h, "https://") && !strings.HasPrefix(h, "http://localhost") && !strings.HasPrefix(h, "http://127.0.0.1") {
			e.mu.Unlock()
			return fmt.Errorf("the host must be an https:// address")
		}
		e.st.Host = h
	}
	if u.Key != nil && strings.TrimSpace(*u.Key) != "" {
		e.st.Key = strings.TrimSpace(*u.Key)
	}
	if u.ProjectNames != nil {
		e.st.ProjectNames = *u.ProjectNames
	}
	if u.HashTargets != nil {
		e.st.HashTargets = *u.HashTargets
	}
	e.sample = nil
	nowSending := e.sending()
	if !nowSending {
		// Turned off: nothing queued is sent.
		e.live, e.hist = nil, nil
		e.histLeft = map[string]int{}
		e.held = map[string]map[string]*usagestats.Call{}
		e.heldList = map[*usagestats.Call]heldCall{}
		e.stopFill = true
	}
	e.dirty = true
	e.mu.Unlock()

	if nowSending && !wasSending && e.src != nil {
		// Everything already read is history from here on.
		counts := e.src.CallCounts()
		e.mu.Lock()
		for id, n := range counts {
			cur := e.st.Cursors[id]
			if cur == nil {
				cur = &cursor{}
				e.st.Cursors[id] = cur
			}
			if n > cur.N {
				cur.B, cur.N = n, n
			}
		}
		e.mu.Unlock()
	}
	e.save(true)
	return nil
}

// Backfill sends every call from before export was turned on, once. It reads
// every transcript from its start, so it is a button, never automatic.
func (e *Exporter) Backfill() error {
	e.mu.Lock()
	if !e.sending() {
		e.mu.Unlock()
		return errors.New("turn on sending to PostHog first")
	}
	if e.backfilling {
		e.mu.Unlock()
		return nil
	}
	e.backfilling, e.stopFill = true, false
	e.mu.Unlock()

	go func() {
		e.src.WalkAll(func(m usagestats.Meta, calls []*usagestats.Call) {
			e.mu.Lock()
			cur := e.st.Cursors[m.Session]
			if cur == nil || cur.B == 0 {
				e.mu.Unlock()
				return
			}
			queued := 0
			for _, c := range calls {
				if c.Index < cur.B {
					e.queue(m, c, true)
					queued++
				}
			}
			if queued == 0 {
				cur.B = 0
				e.dirty = true
			}
			// Otherwise the cursor moves once the last of them is sent, so a
			// restart part way re-sends this transcript's history rather than
			// losing it; the uuid makes the re-send harmless.
			e.mu.Unlock()
			// Hold the queue to a bound: wait for the sender to drain it.
			for {
				e.mu.Lock()
				n, stop := len(e.hist), e.stopFill
				e.mu.Unlock()
				if stop || n < maxBatch*2 {
					return
				}
				time.Sleep(time.Second)
			}
		}, func() bool {
			e.mu.Lock()
			defer e.mu.Unlock()
			return e.stopFill
		})
		e.mu.Lock()
		e.backfilling = false
		e.backfilled = !e.stopFill
		e.mu.Unlock()
	}()
	return nil
}

// Run sends queued events until ctx ends: one request at most every minute,
// and nothing at all while the queue is empty.
func (e *Exporter) Run(ctx context.Context) {
	for {
		e.mu.Lock()
		empty := len(e.live)+len(e.hist) == 0
		wait := time.Until(e.nextSend)
		e.mu.Unlock()
		if empty {
			select {
			case <-ctx.Done():
				e.save(true)
				return
			case <-e.wake:
				continue
			}
		}
		if wait > 0 {
			select {
			case <-ctx.Done():
				e.save(true)
				return
			case <-time.After(wait):
			}
		}
		e.sendOnce(ctx)
		e.save(false)
	}
}

// sendOnce sends one batch, live events first.
func (e *Exporter) sendOnce(ctx context.Context) {
	e.mu.Lock()
	if !e.sending() {
		e.live, e.hist = nil, nil
		e.mu.Unlock()
		return
	}
	hist := false
	var batch []event
	if len(e.live) > 0 {
		batch = e.live[:min(len(e.live), maxBatch)]
	} else {
		batch, hist = e.hist[:min(len(e.hist), maxBatch)], true
	}
	host := e.st.Host
	if host == "" {
		host = DefaultHost
	}
	key := e.st.Key
	e.mu.Unlock()

	status, err := post(ctx, e.client, host, key, batch, hist)

	e.mu.Lock()
	defer e.mu.Unlock()
	e.nextSend = time.Now().Add(sendEvery)
	if err == nil {
		if hist {
			e.hist = e.hist[len(batch):]
			for _, ev := range batch {
				e.histLeft[ev.session]--
				if e.histLeft[ev.session] <= 0 {
					delete(e.histLeft, ev.session)
					if cur := e.st.Cursors[ev.session]; cur != nil {
						cur.B = 0
					}
				}
			}
		} else {
			e.live = e.live[len(batch):]
		}
		e.st.Sent += int64(len(batch))
		e.st.LastSentAt = time.Now().UnixMilli()
		e.lastErr, e.backoff = "", 0
		e.dirty = true
		return
	}
	e.lastErr = err.Error()
	if status == http.StatusBadRequest || status == http.StatusRequestEntityTooLarge {
		// The batch itself was refused; sending it again would be refused
		// again, so it is dropped rather than retried for ever.
		if hist {
			e.hist = e.hist[len(batch):]
		} else {
			e.live = e.live[len(batch):]
		}
		e.dropped += int64(len(batch))
		return
	}
	if e.backoff == 0 {
		e.backoff = sendEvery
	} else {
		e.backoff = min(e.backoff*2, maxBackoff)
	}
	e.nextSend = time.Now().Add(e.backoff)
}

// post sends one gzipped batch to PostHog's batch endpoint.
func post(ctx context.Context, c *http.Client, host, key string, batch []event, hist bool) (int, error) {
	body := map[string]any{"api_key": key, "batch": batch}
	if hist {
		body["historical_migration"] = true
	}
	raw, err := json.Marshal(body)
	if err != nil {
		return 0, err
	}
	var gz bytes.Buffer
	w := gzip.NewWriter(&gz)
	_, _ = w.Write(raw)
	_ = w.Close()
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, host+"/batch/", &gz)
	if err != nil {
		return 0, err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Content-Encoding", "gzip")
	req.Header.Set("User-Agent", "kunai-xray")
	resp, err := c.Do(req)
	if err != nil {
		return 0, fmt.Errorf("could not reach PostHog: %v", trimErr(err))
	}
	defer resp.Body.Close()
	_, _ = io.Copy(io.Discard, io.LimitReader(resp.Body, 64<<10))
	if resp.StatusCode/100 != 2 {
		switch resp.StatusCode {
		case http.StatusUnauthorized, http.StatusForbidden:
			return resp.StatusCode, fmt.Errorf("PostHog refused the project key (%d)", resp.StatusCode)
		}
		return resp.StatusCode, fmt.Errorf("PostHog answered %d", resp.StatusCode)
	}
	return resp.StatusCode, nil
}

// trimErr keeps a transport error short; it never contains the key, which
// travels in the body rather than the URL.
func trimErr(err error) string {
	s := err.Error()
	if len(s) > 200 {
		s = s[:200]
	}
	return s
}

// save writes the state if it changed, at most once a minute unless forced.
func (e *Exporter) save(force bool) {
	e.mu.Lock()
	defer e.mu.Unlock()
	if e.path == "" || !e.dirty {
		return
	}
	if !force && time.Since(e.saved) < saveEvery {
		return
	}
	b, err := json.Marshal(e.st)
	if err != nil {
		return
	}
	tmp := e.path + ".tmp"
	if os.WriteFile(tmp, b, 0o600) == nil && os.Rename(tmp, e.path) == nil {
		e.dirty, e.saved = false, time.Now()
	}
}

// eventUUID is a version-4-shaped UUID made from the keyed hash of a
// transcript and a call index: the same call always gets the same id.
func eventUUID(h hasher, session string, call int) string {
	m := hmac.New(sha256.New, h)
	fmt.Fprintf(m, "%s:%d", session, call)
	b := m.Sum(nil)[:16]
	b[6] = b[6]&0x0f | 0x40
	b[8] = b[8]&0x3f | 0x80
	x := hex.EncodeToString(b)
	return x[:8] + "-" + x[8:12] + "-" + x[12:16] + "-" + x[16:20] + "-" + x[20:]
}
