package codex

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

func TestCatalogContextLimits(t *testing.T) {
	t.Setenv("KUNAI_CODEX_WINDOW", "")
	entries, err := parseCodexCatalog([]byte(`{"models":[
		{"slug":"large","context_window":272000,"max_context_window":1000000,"auto_compact_token_limit":250000},
		{"slug":"small","context_window":200000,"effective_context_window_percent":90},
		{"id":"legacy"},
		{"slug":"bad","context_window":"1000000","max_context_window":-1},
		{"slug":"bad-percent","context_window":200000,"effective_context_window_percent":101},
		{"slug":"overflow","context_window":9223372036854775807},
		{"slug":"codex-auto-review","context_window":1000000}
	]}`))
	if err != nil {
		t.Fatal(err)
	}
	if len(entries) != 6 {
		t.Fatalf("entries = %d", len(entries))
	}
	for _, tc := range []struct{ index, window, budget int }{
		{0, 1000000, 950000}, {1, 200000, 180000}, {2, 272000, 260000},
		{3, 272000, 260000}, {4, 200000, 190000}, {5, 272000, 260000},
	} {
		got := entries[tc.index].limits()
		if got.Window != tc.window || got.InputBudget != tc.budget {
			t.Errorf("%s: %+v", entries[tc.index].ID, got)
		}
	}
}

func TestCachedLimitsOverrideAndExpiry(t *testing.T) {
	t.Setenv("KUNAI_CODEX_WINDOW", "")
	p := &Proxy{mc: modelsCache{entries: []modelInfo{{ID: "gpt-new", ContextWindow: 272000, MaxContextWindow: 1000000}}, at: time.Now()}}
	if got := p.ContextLimits("gpt-new(high)"); got.Window != 1000000 || got.InputBudget != 950000 {
		t.Fatal(got)
	}
	if got := p.ContextLimits("gpt-unknown"); got.Window != 272000 {
		t.Fatal(got)
	}
	p.mc.at = time.Now().Add(-modelsMaxAge - time.Second)
	if got := p.ContextLimits("gpt-new"); got.Window != 272000 {
		t.Fatal(got)
	}
	t.Setenv("KUNAI_CODEX_WINDOW", "700000")
	if got := p.ContextLimits("gpt-new"); got.Window != 700000 || got.InputBudget != 700000 {
		t.Fatal(got)
	}
	t.Setenv("KUNAI_CODEX_WINDOW", "-1")
	if got := p.ContextLimits("gpt-new"); got.Window != 272000 {
		t.Fatal(got)
	}
}

func TestCatalogRefreshCoalescesAndBacksOff(t *testing.T) {
	t.Setenv("KUNAI_CODEX_WINDOW", "")
	var calls atomic.Int32
	var fail atomic.Bool
	up := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		calls.Add(1)
		if fail.Load() {
			w.WriteHeader(503)
			return
		}
		fmt.Fprint(w, `{"models":[{"slug":"gpt-new","max_context_window":1000000}]}`)
	}))
	defer up.Close()
	p := NewProxy(writeToken(t), true)
	p.baseURL = up.URL
	var wg sync.WaitGroup
	for range 20 {
		wg.Go(func() { p.RefreshModels(context.Background()) })
	}
	wg.Wait()
	if got := calls.Load(); got != 1 {
		t.Fatalf("%d refreshes, want 1", got)
	}
	p.mc.at = time.Now().Add(-modelsTTL - time.Second)
	p.mc.nextAttempt = time.Time{}
	fail.Store(true)
	p.RefreshModels(context.Background())
	p.RefreshModels(context.Background())
	if got := calls.Load(); got != 2 {
		t.Fatalf("%d calls after failed refresh, want 2", got)
	}
	if got := p.ContextLimits("gpt-new"); got.Window != 1000000 {
		t.Fatalf("brief outage lost good capacity: %+v", got)
	}
	p.mc.nextAttempt = time.Time{}
	p.mc.at = time.Now().Add(-modelsMaxAge - time.Second)
	p.RefreshModels(context.Background())
	if got := p.ContextLimits("gpt-new"); got.Window != 272000 {
		t.Fatalf("expired data granted capacity: %+v", got)
	}
}

func TestProxyUsesCatalogBudget(t *testing.T) {
	t.Setenv("KUNAI_CODEX_WINDOW", "")
	for _, tc := range []struct {
		name        string
		window      int
		turns       int
		oldRetained bool
		status      int
	}{
		{"large", 1000000, 2, true, 200}, {"small", 200000, 2, false, 200}, {"latest-too-large", 200000, 1, false, 400},
	} {
		t.Run(tc.name, func(t *testing.T) {
			var received string
			up := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				if strings.HasPrefix(r.URL.Path, "/models") {
					fmt.Fprintf(w, `{"models":[{"slug":"gpt-test","context_window":%d}]}`, tc.window)
					return
				}
				b, _ := io.ReadAll(r.Body)
				received = string(b)
				w.Header().Set("Content-Type", "text/event-stream")
				fmt.Fprint(w, cleanCodexStream)
			}))
			defer up.Close()
			p := NewProxy(writeToken(t), true)
			p.baseURL = up.URL
			messages := []map[string]string{{"role": "user", "content": "old-marker" + strings.Repeat("a", 600000)}, {"role": "user", "content": "latest-marker" + strings.Repeat("b", 600000)}}
			if tc.turns == 1 {
				messages = []map[string]string{{"role": "user", "content": strings.Repeat("a", 1200000)}}
			}
			body, _ := json.Marshal(map[string]any{"model": "gpt-test", "stream": true, "messages": messages})
			rec := httptest.NewRecorder()
			p.handleMessages(rec, httptest.NewRequest("POST", "/v1/messages", strings.NewReader(string(body))))
			if rec.Code != tc.status {
				t.Fatalf("status %d, want %d: %.200s", rec.Code, tc.status, rec.Body.String())
			}
			if tc.status == 200 {
				if strings.Contains(received, "old-marker") != tc.oldRetained {
					t.Fatalf("old turn retained=%v", !tc.oldRetained)
				}
				if !strings.Contains(received, "latest-marker") {
					t.Fatal("latest turn lost")
				}
			} else if !strings.Contains(rec.Body.String(), "prompt is too long") || received != "" {
				t.Fatal("unfit turn was sent upstream")
			}
		})
	}
}
