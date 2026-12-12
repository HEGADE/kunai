package usagestats

// X-ray: where the tokens went, and which of it was waste.
//
// The usage report answers "what did this cost"; X-ray answers "why", in the
// form somebody can act on: a ranked list of findings, each with a dollar
// figure, the evidence that produced it, and what to change. Everything here is
// derived from the index the usage scan already keeps (walk.go), so a report is
// a pass over a few hundred small records, never over a transcript. The one
// exception is a single session's drill-down (Session), which reads that one
// transcript on demand and keeps nothing.
//
// The dollar figures are the same counterfactual API prices the usage page
// uses, and they are estimates in one more way: a tool result's size in tokens
// is taken from its length (four bytes a token), since the transcript records
// usage per call and not per block.

import (
	"fmt"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/hegade/kunai/internal/project"
)

// XRayQuery selects the period.
type XRayQuery struct {
	Days int // the trailing window; 0 means everything
}

// XRay is the summary: the headline, the findings, the rollups.
type XRay struct {
	Days     int   `json:"days"`
	From     int64 `json:"from"` // unix ms of the window's start; 0 for all time
	Sessions int   `json:"sessions"`
	Calls    int64 `json:"calls"`

	// Spend is the window's cost, split by what the tokens were.
	Spend    float64 `json:"spend"`
	Fresh    float64 `json:"fresh"`     // uncached input
	Write    float64 `json:"write"`     // cache writes
	Read     float64 `json:"read"`      // cache reads: re-reading the context
	Output   float64 `json:"output"`    // what the model wrote
	Carried  float64 `json:"carried"`   // the part of Read that was re-reading tool results
	Unpriced int64   `json:"unpriced"`  // calls on models with no known rate
	Agents   float64 `json:"subagents"` // what subagents spent, inside Spend

	Findings []Finding `json:"findings"`

	ByProject []Rollup    `json:"by_project"`
	ByModel   []Rollup    `json:"by_model"`
	ByTool    []ToolRoll  `json:"by_tool"`
	ByKind    []Rollup    `json:"by_kind"`
	Top       []SessionXR `json:"top_sessions"`
}

// Finding is one thing worth changing.
type Finding struct {
	Kind     string  `json:"kind"` // repeat_read | big_result | long_context | compacts_often | overhead | fanout | cache_miss
	Title    string  `json:"title"`
	Dollars  float64 `json:"dollars"`
	Evidence string  `json:"evidence"`
	Fix      string  `json:"fix"`
	Session  string  `json:"session,omitempty"`
	Project  string  `json:"project,omitempty"`
	Call     int     `json:"call,omitempty"` // a call index in that session, 0-based; -1 if none
	Target   string  `json:"target,omitempty"`
	// Facts are the numbers the prose above was written from, so a client
	// can phrase a finding its own way without parsing English. Additive:
	// a client that does not know them reads the prose.
	Facts *Facts `json:"facts,omitempty"`
}

// Facts are a finding's numbers. Which are set depends on the kind; each
// field says what it is for the kinds that use it.
type Facts struct {
	// N is the count the title names: rebuilds (cache_miss), subagents
	// (fanout), reads (repeat_read), later calls that re-read a result
	// (big_result), compactions (compacts_often), sessions (overhead).
	N int `json:"n,omitempty"`
	// Tokens is the size: the peak context (long_context), the largest
	// rewrite (cache_miss), the result (big_result), the average starting
	// prompt (overhead), one repeated copy (repeat_read).
	Tokens int64 `json:"tokens,omitempty"`
	// Calls is how many calls the dollars cover.
	Calls int64 `json:"calls,omitempty"`
	// Compactions over the session's life (long_context).
	Compactions int `json:"compactions,omitempty"`
	// Threshold is the context past which re-reading is counted (long_context).
	Threshold int64 `json:"threshold,omitempty"`
	// Idle is how many rebuilds followed a pause longer than the cache lives
	// (cache_miss); the rest happened with the cache still warm.
	Idle int `json:"idle,omitempty"`
	// Repeats is how many reads came while an earlier copy was in context.
	Repeats int `json:"repeats,omitempty"`
	// Tool is the tool that returned the result (big_result).
	Tool string `json:"tool,omitempty"`
	// Per10k is what removing 10k tokens of starting prompt would save (overhead).
	Per10k float64 `json:"per_10k,omitempty"`
	// Types counts subagents by type (fanout).
	Types map[string]int `json:"types,omitempty"`
}

// Rollup is a slice of the spend.
type Rollup struct {
	Name     string  `json:"name"`
	Cost     float64 `json:"cost"`
	Calls    int64   `json:"calls"`
	Sessions int     `json:"sessions,omitempty"`
}

// ToolRoll is one tool across the window.
type ToolRoll struct {
	Name    string  `json:"name"`
	Calls   int     `json:"calls"`
	Errors  int     `json:"errors"`
	Tokens  int64   `json:"result_tokens"`
	Carried float64 `json:"carried"`
}

// SessionXR is one session in the summary.
type SessionXR struct {
	ID       string  `json:"id"`
	Title    string  `json:"title,omitempty"`
	Project  string  `json:"project"`
	Kind     string  `json:"kind"`
	Account  string  `json:"account,omitempty"`
	Model    string  `json:"model,omitempty"`
	Cost     float64 `json:"cost"`
	Calls    int     `json:"calls"`
	Agents   int     `json:"subagents,omitempty"`
	MaxCtx   int64   `json:"max_context"`
	Comp     int     `json:"compactions"`
	Carried  float64 `json:"carried"`
	Last     int64   `json:"last"`
	Overhead int64   `json:"overhead"`
}

// projectNames caches cwd -> project name; a stat walk per session per report
// would be cheap, but not free, and the answer does not change.
var projectNames sync.Map

// ProjectOf names the codebase a session's folder belongs to: its git root's
// name, or the folder's own name when it is in none.
func ProjectOf(cwd string) string {
	if cwd == "" {
		return "(unknown)"
	}
	if v, ok := projectNames.Load(cwd); ok {
		return v.(string)
	}
	dir := cwd
	// A worktree is a checkout OF a codebase, named after the task; the
	// codebase is the folder that holds the worktrees folder.
	for _, sep := range []string{"/.claude/worktrees/", "/.kunai/worktrees/", "/.kunai-nightly/worktrees/"} {
		if i := strings.Index(dir, sep); i > 0 {
			dir = dir[:i]
			break
		}
	}
	name := filepath.Base(dir)
	if root := project.Root(dir); root != "" {
		name = filepath.Base(root)
	}
	projectNames.Store(cwd, name)
	return name
}

// session is a main transcript with its subagents folded in, for one report.
type session struct {
	path   string
	x      *XState
	cost   float64 // in the window, main + subagents
	calls  int64
	agents []*XState
	agentC float64
	active bool
	// In the window, from the dated rows: the main transcript's own calls and
	// what its carried results, lost caches and long context cost.
	wCalls   int64
	wCarried float64
	wMiss    float64
	wExcess  float64
	span     string // what the w* figures cover: "in the period" or "in all"
}

// XRay builds the summary for a window from the current index. It does not
// scan; call Refresh for that.
func (c *Collector) XRay(q XRayQuery) *XRay {
	c.mu.Lock()
	files := c.files
	c.mu.Unlock()
	return buildXRay(files, c.tbl, q, time.Now())
}

func buildXRay(files map[string]*fileState, tbl *Table, q XRayQuery, now time.Time) *XRay {
	out := &XRay{Days: q.Days}
	fromDay := ""
	if q.Days > 0 {
		from := time.Date(now.Year(), now.Month(), now.Day(), 0, 0, 0, 0, time.Local).AddDate(0, 0, -(q.Days - 1))
		fromDay = from.Format("2006-01-02")
		out.From = from.UnixMilli()
	}

	sessions := map[string]*session{}
	get := func(id string) *session {
		s := sessions[id]
		if s == nil {
			s = &session{}
			sessions[id] = s
		}
		return s
	}
	models := map[string]*Rollup{}
	for path, fs := range files {
		x := fs.X
		if x == nil {
			continue
		}
		var cost, carried, miss, excess float64
		var calls int64
		for _, r := range fs.Rows {
			if r.Day < fromDay {
				continue
			}
			cst, priced := tbl.Cost(r.Model, r.Tokens)
			cost += cst
			calls += r.Responses
			out.Calls += r.Responses
			out.Spend += cst
			if !priced {
				out.Unpriced += r.Responses
			} else {
				rt := tbl.rates(r.Model)
				out.Fresh += float64(r.Input) * rt.in
				out.Write += (float64(r.CacheWrite5m)*rt.w5 + float64(r.CacheWrite1h)*rt.w1) * rt.in
				out.Read += float64(r.CacheRead) * rt.cr * rt.in
				out.Output += float64(r.Output) * rt.out
				carried += float64(r.Carried) * rt.cr * rt.in
				miss += (float64(r.MissW5)*(rt.w5-rt.cr) + float64(r.MissW1)*(rt.w1-rt.cr)) * rt.in
				excess += float64(r.Excess) * rt.cr * rt.in
			}
			m := models[r.Model]
			if m == nil {
				m = &Rollup{Name: r.Model}
				models[r.Model] = m
			}
			m.Cost += cst
			m.Calls += r.Responses
		}
		out.Carried += carried
		if x.Parent != "" {
			s := get(x.Parent)
			s.agents = append(s.agents, x)
			s.agentC += cost
			s.wCarried += carried
			s.cost += cost
			s.calls += calls
			out.Agents += cost
			if calls > 0 {
				s.active = true
			}
			continue
		}
		s := get(x.Sess)
		s.path, s.x, s.span = path, x, "in the period"
		s.cost += cost
		s.calls += calls
		s.wCalls += calls
		s.wCarried += carried
		s.wMiss += miss
		s.wExcess += excess
		if calls > 0 {
			s.active = true
		}
	}
	for _, m := range models {
		out.ByModel = append(out.ByModel, *m)
	}
	sort.Slice(out.ByModel, func(i, j int) bool { return out.ByModel[i].Cost > out.ByModel[j].Cost })

	projects := map[string]*Rollup{}
	kinds := map[string]*Rollup{}
	tools := map[string]*ToolRoll{}
	type over struct {
		tok, calls int64
		dollars    float64
		sessions   int
		maxTok     int64
		maxID      string
	}
	overheads := map[string]*over{}

	for id, s := range sessions {
		if !s.active || s.x == nil {
			continue
		}
		x := s.x
		out.Sessions++
		proj := ProjectOf(x.Cwd)
		kind := x.Kind
		if kind == "" {
			kind = "normal"
		}
		add := func(m map[string]*Rollup, k string) {
			r := m[k]
			if r == nil {
				r = &Rollup{Name: k}
				m[k] = r
			}
			r.Cost += s.cost
			r.Calls += s.calls
			r.Sessions++
		}
		add(projects, proj)
		add(kinds, kind)

		carried := s.wCarried
		for _, st := range append([]*XState{x}, s.agents...) {
			for name, ta := range st.Tools {
				tr := tools[name]
				if tr == nil {
					tr = &ToolRoll{Name: name}
					tools[name] = tr
				}
				tr.Calls += ta.N
				tr.Errors += ta.Err
				tr.Tokens += ta.Tok
				tr.Carried += ta.Carried
			}
		}

		out.Top = append(out.Top, SessionXR{
			ID: id, Title: x.Title, Project: proj, Kind: kind, Account: x.Acct, Model: x.Model,
			Cost: s.cost, Calls: x.Calls, Agents: len(s.agents), MaxCtx: x.MaxCtx, Comp: x.Comp,
			Carried: carried, Last: x.Last, Overhead: x.Over,
		})

		label := sessionLabel(x, proj)
		life := label
		if out.From > 0 && x.First > 0 && x.First < out.From {
			// Some findings are over the session's whole life (which results
			// were biggest, which files were read again), and this one began
			// before the window. Saying so keeps those figures honest.
			life += " (whole session, since " + time.UnixMilli(x.First).Format("Jan 2") + ")"
		}
		out.Findings = append(out.Findings, sessionFindings(id, label, life, proj, x, s, tbl)...)

		if x.Over > 0 && x.Calls > 0 {
			r := tbl.rates(x.Model)
			o := overheads[proj]
			if o == nil {
				o = &over{}
				overheads[proj] = o
			}
			o.tok += x.Over
			o.calls += s.wCalls
			o.sessions++
			o.dollars += float64(x.Over) * float64(s.wCalls) * r.in * r.cr
			if x.Over > o.maxTok {
				o.maxTok, o.maxID = x.Over, id
			}
		}
	}

	for proj, o := range overheads {
		avg := o.tok / int64(o.sessions)
		if avg < 15_000 || o.dollars < 1 {
			continue
		}
		per10k := o.dollars * 10_000 / float64(avg)
		out.Findings = append(out.Findings, Finding{
			Kind:     "overhead",
			Title:    fmt.Sprintf("Every call in %s starts with ~%s tokens", proj, kTok(avg)),
			Dollars:  o.dollars,
			Evidence: fmt.Sprintf("%s, %d calls; the first call of each already carried %s on average (largest %s)", plural(o.sessions, "session"), o.calls, kTok(avg), kTok(o.maxTok)),
			Fix:      fmt.Sprintf("That is the system prompt, tool definitions, CLAUDE.md and memory, re-read on every call. Trimming CLAUDE.md and unused MCP servers or skills saves about $%.2f here per 10k tokens removed.", per10k),
			Session:  o.maxID,
			Project:  proj,
			Call:     0,
			Facts:    &Facts{N: o.sessions, Tokens: avg, Calls: o.calls, Per10k: per10k},
		})
	}

	sort.Slice(out.Findings, func(i, j int) bool { return out.Findings[i].Dollars > out.Findings[j].Dollars })
	if len(out.Findings) > 40 {
		out.Findings = out.Findings[:40]
	}
	if out.Findings == nil {
		out.Findings = []Finding{}
	}

	for _, r := range projects {
		out.ByProject = append(out.ByProject, *r)
	}
	for _, r := range kinds {
		out.ByKind = append(out.ByKind, *r)
	}
	for _, t := range tools {
		out.ByTool = append(out.ByTool, *t)
	}
	sort.Slice(out.ByProject, func(i, j int) bool { return out.ByProject[i].Cost > out.ByProject[j].Cost })
	sort.Slice(out.ByKind, func(i, j int) bool { return out.ByKind[i].Cost > out.ByKind[j].Cost })
	sort.Slice(out.ByTool, func(i, j int) bool {
		if out.ByTool[i].Carried != out.ByTool[j].Carried {
			return out.ByTool[i].Carried > out.ByTool[j].Carried
		}
		return out.ByTool[i].Calls > out.ByTool[j].Calls
	})
	sort.Slice(out.Top, func(i, j int) bool { return out.Top[i].Cost > out.Top[j].Cost })
	if len(out.Top) > 25 {
		out.Top = out.Top[:25]
	}
	return out
}

func sessionLabel(x *XState, proj string) string {
	if x.Title != "" {
		return "“" + x.Title + "”"
	}
	return "a " + proj + " session"
}

// sessionFindings is what one session (with its subagents) has to say.
func sessionFindings(id, label, life, proj string, x *XState, s *session, tbl *Table) []Finding {
	var out []Finding
	f := func(kind, title string, dollars float64, evidence, fix string, call int, target string, facts *Facts) {
		out = append(out, Finding{Kind: kind, Title: title, Dollars: dollars, Evidence: evidence, Fix: fix,
			Session: id, Project: proj, Call: call, Target: target, Facts: facts})
	}

	// The same file read again while the first copy was still in context.
	for file, fa := range x.Files {
		if fa.Rep < 1 || fa.Cost < 0.25 {
			continue
		}
		f("repeat_read",
			fmt.Sprintf("%s read %d times in one session", file, fa.Reads),
			fa.Cost,
			fmt.Sprintf("%s: %d of those reads came while an earlier copy was still in context (%s each)", life, fa.Rep, kTok(fa.RepTok/int64(fa.Rep))),
			"The earlier copy was still there. Ask for the lines that changed (Read with offset and limit), or say in CLAUDE.md where the parts it keeps looking for live.",
			-1, file, &Facts{N: fa.Reads, Repeats: fa.Rep, Tokens: fa.RepTok / int64(fa.Rep)})
	}

	// Big results carried for many calls.
	items := append(append([]Item{}, x.Done...), x.Open...)
	sortItems(items)
	for i, it := range items {
		if i >= 3 || it.Carried < 0.5 {
			break
		}
		what := it.Tool
		if it.Target != "" {
			what += " " + it.Target
		}
		f("big_result",
			fmt.Sprintf("%s %s-token %s result was re-read on %d later calls", article(kTok(it.Tok)), kTok(it.Tok), it.Tool, it.Later),
			it.Carried,
			fmt.Sprintf("%s, call %d: %s", life, it.Call+1, what),
			bigResultFix(it.Tool),
			it.Call, it.Target, &Facts{N: it.Later, Tokens: it.Tok, Tool: it.Tool})
	}

	// Calls re-reading a context far past what most tasks need.
	if s.wExcess >= 1 {
		title := fmt.Sprintf("Ran to %s tokens of context without compacting", kTok(x.MaxCtx))
		fix := "Compact at a natural break (/compact), or start a fresh session for the next task. What a call re-reads past the first 150k is what this figure counts."
		if x.Comp > 0 {
			title = fmt.Sprintf("Context ran far past %s between compactions (up to %s)", kTok(longCtx), kTok(x.MaxCtx))
			fix = "It compacts only when the window is nearly full, so most calls re-read a huge context. Compacting earlier at a natural break, or a fresh session per task, keeps each call's re-read small. What a call re-reads past the first 150k is what this figure counts."
		}
		f("long_context", title, s.wExcess,
			fmt.Sprintf("%s: %s %s, compacted %s over its life", label, plural(int(s.wCalls), "call"), s.span, plural(x.Comp, "time")),
			fix, -1, "", &Facts{Tokens: x.MaxCtx, Calls: s.wCalls, Compactions: x.Comp, Threshold: longCtx})
	}

	// Compacting so often that rebuilding the cache is itself a cost.
	if x.Comp >= 4 && x.Calls/x.Comp < 80 && x.Rebuild >= 1 {
		f("compacts_often",
			fmt.Sprintf("Compacted %d times, every %d calls", x.Comp, x.Calls/x.Comp),
			x.Rebuild,
			fmt.Sprintf("%s: each compaction re-wrote the cache from scratch on the next call", life),
			"The window fills fast. Big tool results (whole files, long logs) are usually why: read less per call, or split the work into sessions that each fit.",
			-1, "", &Facts{N: x.Comp, Calls: int64(x.Calls)})
	}

	// Subagents.
	if len(s.agents) >= 3 && s.agentC >= 1 {
		types := map[string]int{}
		for _, a := range s.agents {
			t := a.Agent
			if t == "" {
				t = "agent"
			}
			types[t]++
		}
		var parts []string
		for t, n := range types {
			parts = append(parts, fmt.Sprintf("%s ×%d", t, n))
		}
		sort.Strings(parts)
		f("fanout",
			fmt.Sprintf("%d subagents cost $%.2f", len(s.agents), s.agentC),
			s.agentC,
			fmt.Sprintf("%s: %s", label, strings.Join(parts, ", ")),
			"Each agent starts a fresh context and reads its own way in. Give each one narrow question, and do not send two agents to read the same files.",
			-1, "", &Facts{N: len(s.agents), Types: types})
	}

	// The cache lost mid-session.
	if x.MissN >= 2 && s.wMiss >= 0.5 {
		ev := fmt.Sprintf("%s: %d calls re-wrote most of the context; the largest re-wrote %s at call %d", label, x.MissN, kTok(x.MissTop), x.MissAt+1)
		warm := x.MissN - x.MissIdle
		var why string
		switch {
		case x.MissIdle == 0:
			why = "None followed a long pause, so the start of the prompt changed under a warm cache: a resume or restart, or a model, effort or tool change. Fewer of those mid-task keeps the cache."
		case warm == 0:
			ev += ", each after a pause longer than the cache lives"
			why = "The prompt cache expires when a session sits idle, and the next call pays to write the whole context again. Compacting before a long break makes that rewrite smaller."
		default:
			ev += fmt.Sprintf("; %d came after a pause longer than the cache lives, %d with it still warm", x.MissIdle, warm)
			why = "An idle pause expires the cache; a warm one is lost when the start of the prompt changes (a resume or restart, or a model, effort or tool change). Compacting before a break and fewer mid-task switches both help."
		}
		f("cache_miss",
			fmt.Sprintf("The cache was rebuilt %d times mid-session", x.MissN),
			s.wMiss, ev, why, x.MissAt, "", &Facts{N: x.MissN, Idle: x.MissIdle, Tokens: x.MissTop})
	}
	return out
}

func bigResultFix(tool string) string {
	switch tool {
	case "Read":
		return "Read the part that matters (offset and limit), or search for it first. A whole file stays in context and is paid for again on every later call."
	case "Bash":
		return "Trim the output at the source: pipe through head, tail or grep, or use a quiet flag. Everything it prints is carried for the rest of the session."
	case "Grep":
		return "Narrow the search (a path, a file type, or files-only output) so it returns the matches you need rather than every line."
	case "Glob":
		return "Narrow the pattern; a listing of thousands of paths is carried like any other text."
	case "Task", "Agent":
		return "Ask the agent for a short answer. Its final report enters the main context and is carried from there."
	case "WebFetch", "WebSearch":
		return "Ask for the part of the page you need; the fetched text is carried for the rest of the session."
	}
	return "Make the result smaller at the source; whatever a tool returns is re-read on every later call until the next compaction."
}

// article is "A" or "An" before a figure as it is read aloud: an 8k, an
// 11k, an 18k, an 80k.
func article(fig string) string {
	n := 0
	for _, c := range fig {
		if c < '0' || c > '9' {
			break
		}
		n = n*10 + int(c-'0')
	}
	if strings.HasPrefix(fig, "8") || n == 11 || n == 18 {
		return "An"
	}
	return "A"
}

func kTok(n int64) string {
	switch {
	case n >= 1_000_000:
		return fmt.Sprintf("%.1fM", float64(n)/1e6)
	case n >= 1000:
		return fmt.Sprintf("%dk", (n+500)/1000)
	}
	return fmt.Sprintf("%d", n)
}

func dur(sec int64) string {
	switch {
	case sec >= 3600:
		return fmt.Sprintf("%dh%02dm", sec/3600, sec%3600/60)
	case sec >= 60:
		return fmt.Sprintf("%d minutes", sec/60)
	}
	return fmt.Sprintf("%d seconds", sec)
}

func plural(n int, word string) string {
	if n == 1 {
		return "1 " + word
	}
	return fmt.Sprintf("%d %ss", n, word)
}
