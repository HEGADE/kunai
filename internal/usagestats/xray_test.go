package usagestats

import (
	"encoding/json"
	"math"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// tx builds a transcript the way the CLI writes one.
type tx struct {
	b   strings.Builder
	n   int
	at  time.Time
	cwd string
}

func newTx() *tx { return &tx{at: time.Now().Add(-time.Hour), cwd: "/work/proj"} }

func (t *tx) ts() string {
	t.at = t.at.Add(10 * time.Second)
	return t.at.UTC().Format(time.RFC3339)
}

func (t *tx) add(v any) {
	b, _ := json.Marshal(v)
	t.b.Write(b)
	t.b.WriteByte('\n')
}

func usage(read, write, out int64) map[string]any {
	return map[string]any{
		"input_tokens": 1, "cache_read_input_tokens": read, "cache_creation_input_tokens": write, "output_tokens": out,
		"cache_creation": map[string]any{"ephemeral_5m_input_tokens": write, "ephemeral_1h_input_tokens": 0},
	}
}

func (t *tx) prompt(s string) {
	t.add(map[string]any{"type": "user", "timestamp": t.ts(), "cwd": t.cwd, "message": map[string]any{"role": "user", "content": s}})
}

// call writes one model call as the CLI does: a line per content block, each
// repeating the same usage. Every tool named gets a tool_use block.
func (t *tx) call(read, write int64, tools ...map[string]any) []string {
	t.n++
	id := "msg_" + itoa(int64(t.n))
	ts := t.ts()
	u := usage(read, write, 100)
	t.add(map[string]any{"type": "assistant", "timestamp": ts, "cwd": t.cwd, "message": map[string]any{
		"id": id, "model": "claude-opus-5", "usage": u, "content": []any{map[string]any{"type": "text", "text": "thinking about it"}}}})
	var ids []string
	for i, tl := range tools {
		tid := id + "_t" + itoa(int64(i+1))
		ids = append(ids, tid)
		t.add(map[string]any{"type": "assistant", "timestamp": ts, "message": map[string]any{
			"id": id, "model": "claude-opus-5", "usage": u,
			"content": []any{map[string]any{"type": "tool_use", "id": tid, "name": tl["name"], "input": tl["input"]}}}})
	}
	return ids
}

func (t *tx) result(id string, bytes int, isErr bool) {
	t.add(map[string]any{"type": "user", "timestamp": t.ts(), "message": map[string]any{"role": "user", "content": []any{
		map[string]any{"type": "tool_result", "tool_use_id": id, "is_error": isErr, "content": strings.Repeat("x", bytes)}}},
		"toolUseResult": map[string]any{"stdout": strings.Repeat("x", bytes)}})
}

func (t *tx) compact() {
	t.add(map[string]any{"type": "system", "subtype": "compact_boundary", "timestamp": t.ts(),
		"compactMetadata": map[string]any{"trigger": "auto", "preTokens": 180000, "postTokens": 9000}})
	t.add(map[string]any{"type": "user", "isCompactSummary": true, "timestamp": t.ts(), "message": map[string]any{"role": "user", "content": "This session is being continued..."}})
}

func read(path string) map[string]any {
	return map[string]any{"name": "Read", "input": map[string]any{"file_path": path}}
}

func bash(cmd string) map[string]any {
	return map[string]any{"name": "Bash", "input": map[string]any{"command": cmd}}
}

func walkString(t *testing.T, body string) (*XState, map[Key]Tokens, []*Call) {
	t.Helper()
	p := filepath.Join(t.TempDir(), "s.jsonl")
	write(t, p, body)
	x := &XState{}
	w := newWalker(x, &Table{})
	var calls []*Call
	w.onCall = func(c *Call) { calls = append(calls, c) }
	if _, err := walkFile(p, 0, w); err != nil {
		t.Fatal(err)
	}
	return x, w.rows, calls
}

// A model call is a message id, not a line. The CLI writes one line per content
// block and repeats the usage on each, so counting lines counted a call that
// thought, spoke and ran two tools four times.
func TestACallIsAMessageNotALine(t *testing.T) {
	tr := newTx()
	tr.prompt("look around")
	tr.call(1000, 500, bash("ls"), bash("pwd"))
	x, rows, _ := walkString(t, tr.b.String())
	if x.Calls != 1 {
		t.Errorf("calls = %d, want 1 (three lines, one message)", x.Calls)
	}
	var tok Tokens
	for _, r := range rows {
		tok.Add(r)
	}
	if tok.Responses != 1 || tok.CacheRead != 1000 {
		t.Errorf("rows = %+v, want one response reading 1000", tok)
	}
	if x.Tools["Bash"].N != 2 {
		t.Errorf("bash calls = %d, want 2", x.Tools["Bash"].N)
	}
}

// A tool result is paid for again by every later call until a compaction drops
// it: its tokens times the calls after it, at the cache-read rate.
func TestCarriedCostCountsLaterCallsUntilCompaction(t *testing.T) {
	tr := newTx()
	tr.prompt("read the lockfile")
	ids := tr.call(1000, 1000, read("/work/proj/package-lock.json"))
	tr.result(ids[0], 40_000, false) // 10k tokens
	for i := 0; i < 5; i++ {
		tr.call(20_000, 100)
	}
	tr.compact()
	for i := 0; i < 5; i++ {
		tr.call(20_000, 100)
	}
	x, _, calls := walkString(t, tr.b.String())

	if x.CarryTok != 50_000 {
		t.Errorf("carried tokens = %d, want 10k x 5 later calls, and none after the compaction", x.CarryTok)
	}
	// Opus 5 reads at $5/M x 0.1.
	want := 50_000 * 5.0 / 1e6 * 0.1
	if math.Abs(x.Carried-want) > 1e-9 {
		t.Errorf("carried $ = %v, want %v", x.Carried, want)
	}
	if x.Comp != 1 || calls[len(calls)-1].Live != 0 {
		t.Errorf("compactions = %d, live after = %d; a compaction drops what was carried", x.Comp, calls[len(calls)-1].Live)
	}
	items := append(append([]Item{}, x.Done...), x.Open...)
	if len(items) != 1 || items[0].Later != 5 || items[0].Target != "package-lock.json" {
		t.Errorf("items = %+v, want the lockfile carried for 5 calls", items)
	}
}

// Reading a file again while the first copy is in context is a repeat; reading
// it after editing it, or after a compaction, or a different range, is not.
func TestRepeatReadsAreOnlyTheWastefulOnes(t *testing.T) {
	tr := newTx()
	tr.prompt("go")
	r := func(in map[string]any) {
		ids := tr.call(5000, 100, in)
		tr.result(ids[0], 8000, false)
	}
	r(read("/work/proj/a.go"))
	r(read("/work/proj/a.go")) // repeat
	ids := tr.call(5000, 100, map[string]any{"name": "Edit", "input": map[string]any{"file_path": "/work/proj/a.go"}})
	tr.result(ids[0], 40, false)
	r(read("/work/proj/a.go")) // after an edit: not a repeat
	r(map[string]any{"name": "Read", "input": map[string]any{"file_path": "/work/proj/a.go", "offset": 10, "limit": 20}})
	tr.compact()
	r(read("/work/proj/a.go")) // after a compaction: not a repeat
	tr.call(5000, 100)

	x, _, _ := walkString(t, tr.b.String())
	fa := x.Files["a.go"]
	if fa == nil || fa.Reads != 5 || fa.Rep != 1 {
		t.Fatalf("a.go = %+v, want 5 reads of which 1 repeat", fa)
	}
	if fa.Cost <= 0 {
		t.Errorf("a repeat has a cost: it is written again and carried")
	}
}

// The first call's context is the fixed overhead; a call that re-writes most of
// a warm context mid-segment is a cache miss.
func TestOverheadAndCacheMiss(t *testing.T) {
	tr := newTx()
	tr.prompt("go")
	tr.call(20_000, 18_000)
	tr.call(38_000, 500)
	tr.call(10_000, 60_000) // lost the cache
	x, _, calls := walkString(t, tr.b.String())
	if x.Over != 38_001 {
		t.Errorf("overhead = %d, want the first call's whole context", x.Over)
	}
	if x.MissN != 1 || !calls[2].Miss || x.MissTop != 60_000 {
		t.Errorf("misses = %d (top %d), want the third call", x.MissN, x.MissTop)
	}
}

// Kinds come from the wrappers kunai puts on its own prompts.
func TestSessionKind(t *testing.T) {
	tr := newTx()
	tr.prompt("<command-name>/clear</command-name>") // harness, not a turn
	tr.prompt("<loop-iteration n=\"1\" of=\"5\">do it</loop-iteration>")
	tr.call(10, 10)
	x, _, _ := walkString(t, tr.b.String())
	if x.Kind != "loop" || x.Turns != 1 {
		t.Errorf("kind = %q turns = %d, want loop and 1", x.Kind, x.Turns)
	}
}

// What a shell call is reported as is the program and never its arguments.
func TestCommandNameIsTheProgramOnly(t *testing.T) {
	for in, want := range map[string]string{
		"npm test -- --watch":                  "npm",
		"cd /home/me/app && go test ./...":     "go",
		"FOO=secret /usr/local/bin/rg -n tok":  "rg",
		"$(echo hi)":                           "",
		"":                                     "",
		"curl -H 'Authorization: Bearer abc'":  "curl",
		`FOO="a b c" make build`:               "make",
		"API_KEY=x eyJhbGciOiJIUzI1NiJ9 --tok": "",
	} {
		if got := CommandName(in); got != want {
			t.Errorf("CommandName(%q) = %q, want %q", in, got, want)
		}
	}
}

// A subagent's transcript is read with its session, counted in the spend, and
// a session that fans out is reported.
func TestSubagentsAreReadAndCounted(t *testing.T) {
	dir := t.TempDir()
	root := filepath.Join(dir, "projects")
	tr := newTx()
	tr.prompt("fan out")
	tr.call(1000, 100)
	write(t, filepath.Join(root, "-proj", "sess.jsonl"), tr.b.String())
	for _, a := range []string{"a1", "a2", "a3"} {
		sub := newTx()
		sub.prompt("look")
		for i := 0; i < 30; i++ {
			sub.call(100_000, 20_000)
		}
		p := filepath.Join(root, "-proj", "sess", "subagents", "agent-"+a+".jsonl")
		write(t, p, sub.b.String())
		write(t, strings.TrimSuffix(p, ".jsonl")+".meta.json", `{"agentType":"Explore"}`)
	}
	c := New(dir, func() []Root { return []Root{{Name: "me", Dir: root}} })
	c.Refresh()
	rep, _ := c.Report()
	if rep.Files != 4 || rep.Models[0].Responses != 91 {
		t.Fatalf("files %d responses %d, want 4 and 91 (1 + 3x30)", rep.Files, rep.Models[0].Responses)
	}
	x := c.XRay(XRayQuery{Days: 7})
	if x.Sessions != 1 || x.Agents <= 0 {
		t.Fatalf("sessions %d agents $%v, want one session whose subagents cost something", x.Sessions, x.Agents)
	}
	var fan *Finding
	for i := range x.Findings {
		if x.Findings[i].Kind == "fanout" {
			fan = &x.Findings[i]
		}
	}
	if fan == nil || !strings.Contains(fan.Evidence, "Explore ×3") || fan.Session != "sess" {
		t.Errorf("fanout finding = %+v", fan)
	}
	d, err := c.Session("sess")
	if err != nil || len(d.Agents) != 3 || d.Agents[0].Type != "Explore" {
		t.Errorf("drill-down = %+v, %v", d, err)
	}
}

// The index is written only when something changed, and at most once a minute:
// an idle poll touches nothing on disk.
func TestIndexIsWrittenOnlyWhenItChanged(t *testing.T) {
	dir := t.TempDir()
	root := filepath.Join(dir, "projects")
	p := filepath.Join(root, "-proj", "s.jsonl")
	write(t, p, line(stamp(time.Now()), "claude-opus-5", 10, 0, 0, 0, 1))
	c := New(dir, func() []Root { return []Root{{Dir: root}} })
	c.Refresh()
	idx := filepath.Join(dir, "usage-index.json")
	info, err := os.Stat(idx)
	if err != nil {
		t.Fatal("first scan must write the index:", err)
	}
	old := time.Now().Add(-time.Hour)
	os.Chtimes(idx, old, old)

	c.Refresh() // nothing new
	if info2, _ := os.Stat(idx); !info2.ModTime().Equal(old) {
		t.Errorf("an idle scan rewrote the index")
	}

	append_(t, p, line(stamp(time.Now()), "claude-opus-5", 5, 0, 0, 0, 1))
	c.Refresh() // changed, but inside the minute
	if info2, _ := os.Stat(idx); !info2.ModTime().Equal(old) {
		t.Errorf("a second write inside a minute")
	}
	c.Flush()
	if info2, _ := os.Stat(idx); info2.ModTime().Equal(old) || info2.Size() == info.Size() {
		t.Errorf("flush did not write the held change")
	}
}

// A message split over a scan boundary is still one call.
func TestDedupSurvivesAScanBoundary(t *testing.T) {
	dir := t.TempDir()
	root := filepath.Join(dir, "projects")
	p := filepath.Join(root, "-proj", "s.jsonl")
	tr := newTx()
	tr.prompt("go")
	tr.call(1000, 100, bash("ls"), bash("pwd"))
	body := tr.b.String()
	lines := strings.SplitAfter(body, "\n")
	write(t, p, strings.Join(lines[:2], "")) // the prompt and the first block
	c := New(dir, func() []Root { return []Root{{Dir: root}} })
	c.Refresh()
	append_(t, p, strings.Join(lines[2:], ""))
	c.Refresh()
	rep, _ := c.Report()
	if rep.Models[0].Responses != 1 {
		t.Errorf("responses = %d, want 1 across the boundary", rep.Models[0].Responses)
	}
}

// A finding carries the numbers its prose was written from, so a client can
// phrase it without parsing English.
func TestFindingsCarryTheirFacts(t *testing.T) {
	x := &XState{Calls: 200, MaxCtx: 976_000, Comp: 5, MissN: 3, MissIdle: 1, MissTop: 947_000, MissAt: 41}
	s := &session{x: x, wCalls: 120, wMiss: 2, wExcess: 9, span: "in all", agentC: 12,
		agents: []*XState{{Agent: "fork"}, {Agent: "general-purpose"}, {Agent: "general-purpose"}}}
	got := map[string]*Facts{}
	for _, f := range sessionFindings("s1", "S", "S", "p", x, s, nil) {
		got[f.Kind] = f.Facts
	}
	if f := got["cache_miss"]; f == nil || f.N != 3 || f.Idle != 1 || f.Tokens != 947_000 {
		t.Errorf("cache_miss facts = %+v", f)
	}
	if f := got["long_context"]; f == nil || f.Tokens != 976_000 || f.Calls != 120 || f.Compactions != 5 || f.Threshold != longCtx {
		t.Errorf("long_context facts = %+v", f)
	}
	if f := got["fanout"]; f == nil || f.N != 3 || f.Types["general-purpose"] != 2 || f.Types["fork"] != 1 {
		t.Errorf("fanout facts = %+v", f)
	}
}

func TestArticleReadsTheFigureAloud(t *testing.T) {
	for fig, want := range map[string]string{"8k": "An", "16k": "A", "11k": "An", "18k": "An", "80k": "An", "1.2M": "A", "812": "An"} {
		if got := article(fig); got != want {
			t.Errorf("article(%q) = %q, want %q", fig, got, want)
		}
	}
}
