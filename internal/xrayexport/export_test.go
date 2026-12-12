package xrayexport

import (
	"compress/gzip"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"math/rand"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/hegade/kunai/internal/usagestats"
)

// Secrets planted in every place a transcript can carry user text. None may
// appear in an event, in any form.
var secrets = []string{
	"sk-ant-api03-SECRETSECRETSECRET",
	"ghp_TOKENTOKENTOKENTOKEN",
	"hunter2-password",
	"/home/alice/clients/acme-merger",
	"acme-merger",
	"feature/secret-branch",
	"AKIAEXAMPLEKEYID",
	"Bearer eyJhbGciOiJIUzI1NiJ9",
	"alice@example.com",
	"my-private-hostname",
}

func line(v any) string {
	b, _ := json.Marshal(v)
	return string(b) + "\n"
}

// transcript writes a session whose every free-text field holds a secret.
func transcript(t *testing.T, root string, r *rand.Rand) string {
	t.Helper()
	pick := func() string { return secrets[r.Intn(len(secrets))] }
	cwd := "/home/alice/clients/acme-merger"
	at := time.Now().Add(-time.Hour)
	ts := func() string { at = at.Add(time.Second); return at.UTC().Format(time.RFC3339) }
	var b strings.Builder
	b.WriteString(line(map[string]any{"type": "ai-title", "aiTitle": "Fix " + pick()}))
	b.WriteString(line(map[string]any{"type": "user", "timestamp": ts(), "cwd": cwd, "gitBranch": "feature/secret-branch",
		"version": "2.1.300", "entrypoint": "sdk-cli", "permissionMode": "auto",
		"message": map[string]any{"role": "user", "content": "please use " + pick() + " and " + pick()}}))
	tools := []map[string]any{
		{"name": "Bash", "input": map[string]any{"command": "curl -H 'Authorization: " + pick() + "' https://" + pick() + "/x"}},
		{"name": "Bash", "input": map[string]any{"command": "API_KEY=" + pick() + " /home/alice/bin/deploy --token " + pick()}},
		{"name": "Read", "input": map[string]any{"file_path": cwd + "/src/" + "acme-merger.go"}},
		{"name": "Read", "input": map[string]any{"file_path": "/etc/" + pick()}},
		{"name": "Grep", "input": map[string]any{"pattern": pick(), "path": cwd}},
		{"name": "Task", "input": map[string]any{"subagent_type": "Explore", "description": pick(), "prompt": pick()}},
		{"name": "mcp__issues__lookup", "input": map[string]any{"q": pick()}},
		{"name": "WebFetch", "input": map[string]any{"url": "https://" + pick(), "prompt": pick()}},
	}
	for i := 0; i < 40; i++ {
		id := fmt.Sprintf("msg_%d", i)
		tool := tools[r.Intn(len(tools))]
		tid := fmt.Sprintf("toolu_%d", i)
		u := map[string]any{"input_tokens": 3, "cache_read_input_tokens": 1000 * i, "cache_creation_input_tokens": 500, "output_tokens": 50}
		stamp := ts()
		b.WriteString(line(map[string]any{"type": "assistant", "timestamp": stamp, "cwd": cwd, "effort": "high",
			"message": map[string]any{"id": id, "model": "claude-opus-5", "stop_reason": "tool_use", "usage": u,
				"content": []any{map[string]any{"type": "text", "text": "I will now use " + pick()}}}}))
		b.WriteString(line(map[string]any{"type": "assistant", "timestamp": stamp, "cwd": cwd,
			"message": map[string]any{"id": id, "model": "claude-opus-5", "usage": u,
				"content": []any{map[string]any{"type": "tool_use", "id": tid, "name": tool["name"], "input": tool["input"]}}}}))
		b.WriteString(line(map[string]any{"type": "user", "timestamp": ts(),
			"message": map[string]any{"role": "user", "content": []any{map[string]any{"type": "tool_result", "tool_use_id": tid,
				"is_error": i%7 == 0, "content": "output mentions " + pick() + " " + pick()}}},
			"toolUseResult": map[string]any{"stdout": pick()}}))
		if i == 20 {
			b.WriteString(line(map[string]any{"type": "system", "subtype": "compact_boundary", "timestamp": ts(), "content": pick(),
				"compactMetadata": map[string]any{"trigger": "auto", "preTokens": 180000, "postTokens": 9000}}))
			b.WriteString(line(map[string]any{"type": "user", "isCompactSummary": true, "timestamp": ts(),
				"message": map[string]any{"role": "user", "content": "Summary: " + pick()}}))
		}
	}
	p := filepath.Join(root, "-home-alice-clients-acme-merger", fmt.Sprintf("sess-%d.jsonl", r.Int63()))
	os.MkdirAll(filepath.Dir(p), 0o755)
	if err := os.WriteFile(p, []byte(b.String()), 0o644); err != nil {
		t.Fatal(err)
	}
	return p
}

// collect reads a corpus and returns every event the exporter would build.
func collect(t *testing.T, opt Options, seed int64) []map[string]any {
	t.Helper()
	dir := t.TempDir()
	root := filepath.Join(dir, "projects")
	r := rand.New(rand.NewSource(seed))
	for i := 0; i < 3; i++ {
		transcript(t, root, r)
	}
	c := usagestats.New(dir, func() []usagestats.Root { return []usagestats.Root{{Name: "alice@example.com", Dir: root}} })
	c.Refresh()
	h := hasher("per-install-secret")
	env := Env{Machine: "my-private-hostname", KunaiVersion: "v1.2.3"}
	var out []map[string]any
	c.WalkAll(func(m usagestats.Meta, calls []*usagestats.Call) {
		for _, cl := range calls {
			out = append(out, Build(h, opt, env, m, cl))
		}
	}, nil)
	if len(out) == 0 {
		t.Fatal("no events built")
	}
	return out
}

// No event carries anything a user typed, a model wrote, or a file held: no
// planted secret, no path, no argument, under every combination of options.
func TestNoForbiddenValueEverLeaves(t *testing.T) {
	for seed := int64(1); seed <= 8; seed++ {
		for _, opt := range []Options{{HashTargets: true}, {}, {ProjectNames: true}, {ProjectNames: true, HashTargets: true}} {
			for _, ev := range collect(t, opt, seed) {
				for k, v := range ev {
					if !Allowed[k] {
						t.Fatalf("field %q is not on the allowed list", k)
					}
					s := fmt.Sprint(v)
					for _, sec := range secrets {
						// The project name is sent in the clear only when asked;
						// it is the folder's own name, not the path.
						if k == "project" && opt.ProjectNames && sec == "acme-merger" {
							continue
						}
						// Likewise a relative file path, only when target
						// hashing is turned off (src/acme-merger.go here).
						if k == "tool_target" && !opt.HashTargets && sec == "acme-merger" && s == "src/acme-merger.go" {
							continue
						}
						if strings.Contains(s, sec) {
							t.Fatalf("seed %d opts %+v: %s=%q leaks %q", seed, opt, k, s, sec)
						}
					}
					if strings.Contains(s, "/") && k != "tool_target" {
						t.Fatalf("%s=%q looks like a path", k, s)
					}
					if k == "tool_target" && (strings.HasPrefix(s, "/") || strings.HasPrefix(s, "~") || strings.Contains(s, "..")) {
						t.Fatalf("tool_target=%q is not relative", s)
					}
					for _, w := range []string{"curl", "deploy", "--token", "Authorization", "https:"} {
						if k != "command_name" && k != "tool_target" && strings.Contains(s, w) {
							t.Fatalf("%s=%q carries command text %q", k, s, w)
						}
					}
				}
				if cn, ok := ev["command_name"]; ok && cn != "curl" && cn != "deploy" {
					t.Fatalf("command_name = %q, want only a program's base name", cn)
				}
			}
		}
	}
}

// The fields a reader needs are there, typed.
func TestEventCarriesTheMetadata(t *testing.T) {
	evs := collect(t, Options{HashTargets: true}, 42)
	ev := evs[len(evs)-1]
	for _, k := range []string{"machine_id", "session_id", "call_index", "turn_index", "model", "provider",
		"cost_usd", "context_tokens", "cache_read_tokens", "cli_version", "session_source", "permission_mode", "effort"} {
		if _, ok := ev[k]; !ok {
			t.Errorf("missing %s in %v", k, ev)
		}
	}
	if ev["session_source"] != "app" || ev["provider"] != "Claude" {
		t.Errorf("source %v provider %v", ev["session_source"], ev["provider"])
	}
	if len(fmt.Sprint(ev["session_id"])) != 16 {
		t.Errorf("session_id %v is not a 16-char hash", ev["session_id"])
	}
	compacted := false
	for _, e := range evs {
		if e["compaction"] == true && e["compaction_trigger"] == "auto" && e["pre_tokens"] == int64(180000) {
			compacted = true
		}
	}
	if !compacted {
		t.Error("no event marks the compaction with its trigger and sizes")
	}
}

// A capture server standing in for PostHog: it records what arrives.
type capture struct {
	mu       sync.Mutex
	requests int
	events   []map[string]any
	keys     []string
	hist     []bool
	status   int
}

func (c *capture) handler(t *testing.T) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		c.mu.Lock()
		defer c.mu.Unlock()
		c.requests++
		if r.URL.Path != "/batch/" || r.Header.Get("Content-Encoding") != "gzip" {
			t.Errorf("request %s %s encoding %q", r.Method, r.URL.Path, r.Header.Get("Content-Encoding"))
		}
		if c.status != 0 {
			w.WriteHeader(c.status)
			return
		}
		gz, err := gzip.NewReader(r.Body)
		if err != nil {
			t.Error(err)
			return
		}
		raw, _ := io.ReadAll(gz)
		var body struct {
			APIKey string           `json:"api_key"`
			Hist   bool             `json:"historical_migration"`
			Batch  []map[string]any `json:"batch"`
		}
		if err := json.Unmarshal(raw, &body); err != nil {
			t.Error(err)
		}
		c.keys = append(c.keys, body.APIKey)
		c.hist = append(c.hist, body.Hist)
		c.events = append(c.events, body.Batch...)
		w.Write([]byte(`{"status":1}`))
	}
}

func TestSendsLiveAndHistoryInBatches(t *testing.T) {
	cap := &capture{}
	srv := httptest.NewServer(cap.handler(t))
	defer srv.Close()
	old := sendEvery
	sendEvery = 10 * time.Millisecond
	defer func() { sendEvery = old }()

	dir := t.TempDir()
	root := filepath.Join(dir, "projects")
	r := rand.New(rand.NewSource(7))
	transcript(t, root, r)
	c := usagestats.New(dir, func() []usagestats.Root { return []usagestats.Root{{Name: "me", Dir: root}} })
	c.Refresh()

	e := New(dir, Env{Machine: "box", KunaiVersion: "test"}, c)
	c.SetSink(e)
	mode, host, key := ModePostHog, srv.URL, "phc_testkey123456"
	if err := e.Apply(Update{Mode: &mode, Host: &host, Key: &key}); err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	go e.Run(ctx)

	// A new session after turning it on flows by itself.
	transcript(t, root, r)
	c.Refresh()
	waitFor(t, func() bool { cap.mu.Lock(); defer cap.mu.Unlock(); return len(cap.events) >= 40 })
	cap.mu.Lock()
	if cap.hist[0] {
		t.Error("live events marked historical")
	}
	if cap.keys[0] != key {
		t.Errorf("key %q", cap.keys[0])
	}
	cap.mu.Unlock()

	// History is only sent by the button, and only once.
	if err := e.Backfill(); err != nil {
		t.Fatal(err)
	}
	waitFor(t, func() bool { cap.mu.Lock(); defer cap.mu.Unlock(); return len(cap.events) >= 80 })
	waitFor(t, func() bool { return !e.Status().BackfillRunning })
	time.Sleep(50 * time.Millisecond)
	cap.mu.Lock()
	n := len(cap.events)
	sawHist := false
	for _, h := range cap.hist {
		sawHist = sawHist || h
	}
	cap.mu.Unlock()
	if n != 80 || !sawHist {
		t.Errorf("events %d (want 80: 40 live + 40 history), historical batch seen %v", n, sawHist)
	}
	_ = e.Backfill()
	time.Sleep(100 * time.Millisecond)
	cap.mu.Lock()
	if len(cap.events) != 80 {
		t.Errorf("a second backfill re-sent history: %d events", len(cap.events))
	}
	uuids := map[any]bool{}
	for _, ev := range cap.events {
		if ev["event"] != EventName || ev["distinct_id"] == "" {
			t.Errorf("bad event %v", ev)
			break
		}
		uuids[ev["uuid"]] = true
	}
	if len(uuids) != len(cap.events) {
		t.Errorf("%d uuids for %d events: each call must have its own", len(uuids), len(cap.events))
	}
	cap.mu.Unlock()

	// An idle scan sends nothing.
	before := cap.requests
	c.Refresh()
	time.Sleep(50 * time.Millisecond)
	if cap.requests != before {
		t.Error("an idle scan produced a request")
	}

	// The state file holds the choice and cursors, never an event.
	cancel()
	time.Sleep(20 * time.Millisecond)
	b, err := os.ReadFile(filepath.Join(dir, "xray-export.json"))
	if err != nil {
		t.Fatal(err)
	}
	if len(b) > 4096 || strings.Contains(string(b), "cost_usd") {
		t.Errorf("state file holds more than cursors (%d bytes)", len(b))
	}
}

func TestRefusedKeyBacksOffAndSaysWhy(t *testing.T) {
	cap := &capture{status: http.StatusUnauthorized}
	srv := httptest.NewServer(cap.handler(t))
	defer srv.Close()
	e := New(t.TempDir(), Env{Machine: "box"}, nil)
	mode, host, key := ModePostHog, srv.URL, "phc_bad"
	e.Apply(Update{Mode: &mode, Host: &host, Key: &key})
	e.mu.Lock()
	e.live = []event{{Event: EventName, DistinctID: "x", Properties: map[string]any{}}}
	e.mu.Unlock()
	e.sendOnce(context.Background())
	st := e.Status()
	if !strings.Contains(st.LastError, "refused the project key") || st.Pending != 1 {
		t.Errorf("status %+v: want the refusal named and the event kept", st)
	}
	if time.Until(e.nextSend) < 50*time.Second {
		t.Error("no backoff after a refusal")
	}
}

func TestOffSendsNothingAndWritesNothing(t *testing.T) {
	dir := t.TempDir()
	e := New(dir, Env{Machine: "box"}, nil)
	if e.Wants() {
		t.Error("export is on by default")
	}
	if _, err := os.Stat(filepath.Join(dir, "xray-export.json")); err == nil {
		t.Error("a machine that never turned export on wrote its file")
	}
}

func waitFor(t *testing.T, ok func() bool) {
	t.Helper()
	for i := 0; i < 300; i++ {
		if ok() {
			return
		}
		time.Sleep(10 * time.Millisecond)
	}
	t.Fatal("timed out")
}

// The same call always gets the same uuid, so history re-sent after a restart
// is deduplicated by PostHog rather than counted twice.
func TestEventUUIDIsStable(t *testing.T) {
	h := hasher("k")
	a, b := eventUUID(h, "s", 3), eventUUID(h, "s", 3)
	if a != b || a == eventUUID(h, "s", 4) || len(a) != 36 || a[14] != '4' {
		t.Errorf("uuid %q / %q", a, b)
	}
}
