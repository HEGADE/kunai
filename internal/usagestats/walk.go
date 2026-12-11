package usagestats

// One pass over a transcript, for everything that wants to know about it.
//
// The usage page and X-ray read the same bytes, and they are read by this one
// walker rather than by two: a second transcript walker would double the cold
// scan over a multi-gigabyte corpus and would sooner or later disagree with the
// first about what counts as a model call. The walker is a state machine fed
// one line at a time. What it accumulates (XState) is small and persists in the
// usage index, so a warm scan resumes from a byte offset exactly as the usage
// scan always did; what it could also say call by call (the drill-down, the
// export) is offered through a callback and never stored.
//
// Two facts about the transcript shape the whole thing.
//
// A model call is NOT a line. The CLI writes an assistant message once per
// content block -- thinking, text, each tool_use -- and repeats the message's
// usage on every one of them, so a call that thought, spoke and ran two tools is
// four lines carrying the same usage four times. Counting lines over-reported
// one real session by 1.9x. A call is a message id, and the last few ids are
// remembered across scans so a message split over a scan boundary is still one.
//
// And a tool result is paid for again on every later call. Everything in the
// context window is re-read, at the cache-read rate, by each model call that
// follows it until a compaction drops it. A 40k-token lockfile read early in a
// long session is therefore not a 40k-token cost but 40k times the number of
// calls after it. That is the "carried cost" this file measures: kept exactly,
// in O(1) per call, as the sum of tokens live in the current segment.

import (
	"bufio"
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"path"
	"path/filepath"
	"sort"
	"strings"
	"time"
)

// Thresholds. Each is a judgement about what is worth telling somebody, so they
// are named rather than buried in the code that uses them.
const (
	// longCtx is where a context starts to be expensive to carry: past it, every
	// call re-reads more than most whole tasks need.
	longCtx = 150_000
	// missMin is the cache write that counts as a miss rather than as ordinary
	// growth: a call that re-wrote at least this much while reading back less
	// than half its context had lost its cache.
	missMin = 20_000
	// imageTokens is what one image in a tool result costs, roughly. Its base64
	// is many times larger than that and must not be counted by length.
	imageTokens = 1600
	// recentIDs is how many message ids are remembered for de-duplication.
	recentIDs = 8
	// Bounds on what one session keeps in the index.
	keepOpen   = 8  // carried-item candidates in the open segment
	keepClosed = 6  // carried items from closed segments
	keepFiles  = 40 // per-file read counts
)

// XState is what one transcript has accumulated. It is the persisted half of
// X-ray: small, bounded and rebuildable from the transcript at any time.
//
// Dollars are priced as the calls are read, at the rate of the model that made
// each call, which is why the index records which price table it was built
// with (a different pricing.json rebuilds it).
type XState struct {
	Sess   string `json:"s,omitempty"`  // session id (the main transcript's)
	Parent string `json:"p,omitempty"`  // for a subagent transcript, its session
	Agent  string `json:"ag,omitempty"` // for a subagent transcript, its type
	Acct   string `json:"ac,omitempty"` // account folder it was found under
	Cwd    string `json:"cwd,omitempty"`
	Kind   string `json:"k,omitempty"`  // review | loop | normal
	Title  string `json:"ti,omitempty"` // the CLI's own name for the session
	Named  bool   `json:"tn,omitempty"` // Title is a rename, which beats a generated one
	Effort string `json:"ef,omitempty"`
	Ver    string `json:"v,omitempty"`  // the CLI version that wrote it, latest
	Entry  string `json:"en,omitempty"` // how the CLI was started: sdk-cli (kunai) or cli (a terminal)
	PMode  string `json:"pm,omitempty"` // the permission mode, latest

	First int64 `json:"f,omitempty"` // unix ms of the first call
	Last  int64 `json:"l,omitempty"` // unix ms of the last call

	Calls int     `json:"n,omitempty"`
	Turns int     `json:"t,omitempty"`
	Model string  `json:"m,omitempty"` // the latest model
	Cost  float64 `json:"$,omitempty"`
	// Unpriced is the count of calls on a model with no known rate. Their tokens
	// still count; their dollars are missing, and the report says so.
	Unpriced int `json:"up,omitempty"`

	Over   int64 `json:"o,omitempty"`  // context of the first call: the fixed overhead
	MaxCtx int64 `json:"mx,omitempty"` // largest context seen

	Comp     int     `json:"c,omitempty"`  // compactions
	Rebuild  float64 `json:"rb,omitempty"` // $ re-writing the cache after each compaction
	Seg      int     `json:"sg,omitempty"` // segment number (compactions so far)
	SegN     int     `json:"sn,omitempty"` // calls in the open segment
	SegMax   int     `json:"sx,omitempty"` // longest segment, in calls
	Live     int64   `json:"lv,omitempty"` // result tokens live in the open segment
	Carried  float64 `json:"cr,omitempty"` // $ of re-reading tool results
	CarryTok int64   `json:"ct,omitempty"` // tokens re-read, summed over calls
	Excess   float64 `json:"ex,omitempty"` // $ of carrying context past longCtx

	MissN   int     `json:"mn,omitempty"`
	Miss    float64 `json:"ms,omitempty"` // $ premium of re-writing a lost cache
	MissTop int64   `json:"mt,omitempty"` // largest single miss, tokens
	MissAt  int     `json:"ma,omitempty"` // call index of it
	MissGap int64   `json:"mg,omitempty"` // seconds idle before it
	// MissIdle is how many misses came after a pause longer than the cache
	// lives; the rest happened with the cache still warm, which means the start
	// of the prompt changed under it.
	MissIdle int `json:"mi,omitempty"`

	Tools map[string]*ToolAgg `json:"tl,omitempty"`
	Files map[string]*FileAgg `json:"fl,omitempty"`
	Open  []Item              `json:"io,omitempty"` // carried candidates, open segment
	Done  []Item              `json:"id,omitempty"` // carried items, closed segments

	Pend map[string]Pend `json:"pd,omitempty"` // tool calls awaiting their result
	IDs  []string        `json:"ids,omitempty"`
}

// ToolAgg is one tool's share of a session.
type ToolAgg struct {
	N       int     `json:"n"`
	Err     int     `json:"e,omitempty"`
	Tok     int64   `json:"t,omitempty"` // result tokens
	Live    int64   `json:"l,omitempty"`
	Carried float64 `json:"c,omitempty"`
}

// FileAgg is one file's reads in a session.
type FileAgg struct {
	Reads  int     `json:"r"`
	Tok    int64   `json:"t,omitempty"`
	Rep    int     `json:"rp,omitempty"` // reads of a file already in context
	RepTok int64   `json:"rt,omitempty"`
	Cost   float64 `json:"c,omitempty"` // $ of the repeats: written again, then carried
	Live   int64   `json:"l,omitempty"` // repeat tokens live in the open segment
	Seg    int     `json:"s"`           // segment it was last read in, plus one; 0 once edited
	Range  string  `json:"g,omitempty"` // the lines that read asked for
}

// Item is one tool result and what carrying it cost.
type Item struct {
	Call    int     `json:"c"`
	Seg     int     `json:"s"`
	Tool    string  `json:"t"`
	Target  string  `json:"g,omitempty"`
	Tok     int64   `json:"k"`
	Later   int     `json:"n,omitempty"` // later calls it stayed in context for
	Carried float64 `json:"$,omitempty"`
}

// Pend is a tool call whose result has not been read yet.
type Pend struct {
	Tool   string `json:"t"`
	Target string `json:"g,omitempty"`
	File   string `json:"f,omitempty"` // a Read's file, relative to cwd
	Range  string `json:"r,omitempty"` // a Read's offset and limit
	Call   int    `json:"c"`
	At     int64  `json:"a,omitempty"`
}

// rates is a model's prices per token, resolved once per model per walk.
type rates struct {
	in, out, cr, w5, w1 float64
	ok                  bool
}

func (t *Table) rates(model string) rates {
	r, ok := t.Rate(model)
	if !ok {
		return rates{}
	}
	w5, w1 := cacheWrite5mMult, cacheWrite1hMult
	if r.CacheWrite > 0 {
		w5, w1 = r.CacheWrite, r.CacheWrite
	}
	return rates{in: r.In / 1e6, out: r.Out / 1e6, cr: r.cacheRead(), w5: w5, w1: w1, ok: true}
}

// Call is one model call as the walker saw it. It is what the drill-down and the
// export are built from, and it is never stored.
type Call struct {
	Index   int
	Turn    int
	Seg     int
	At      int64 // unix ms
	Model   string
	Effort  string
	Stop    string
	Tokens  Tokens
	Context int64
	Cost    float64
	Priced  bool
	Carried float64 // $ of re-reading earlier tool results on this call
	Live    int64   // result tokens re-read on this call
	Miss    bool
	Tools   []ToolCall
	Gap     int64 // seconds since the previous call
	// Compact is the compaction that came right before this call, if one did.
	Compact *Compaction
	// Mode is the permission mode in force.
	Mode string
}

// ToolCall is one tool a call invoked, filled in with its result once read.
type ToolCall struct {
	ID         string
	Name       string
	Target     string // a short label: a relative path, a command, a pattern
	File       string // a Read/Edit/Write's file, relative to cwd
	Range      string // a Read's offset and limit, when it asked for part
	Command    string // the first word of a shell command
	Agent      string // a Task's subagent type
	At         int64
	ResultAt   int64
	ResultTok  int64
	ResultSize int64
	Error      bool
	Done       bool
}

// Compaction is a boundary as the walker saw it.
type Compaction struct {
	At      int64  `json:"at"`
	Trigger string `json:"trigger,omitempty"` // manual | auto
	Pre     int64  `json:"pre_tokens,omitempty"`
	Post    int64  `json:"post_tokens,omitempty"`
	Call    int    `json:"call"` // calls before it
}

// walker turns lines into state. The callbacks are nil on the scan path.
type walker struct {
	st       *XState
	tbl      *Table
	rate     map[string]rates
	rows     map[Key]Tokens
	calls    map[string]*Call // pending callback calls by tool_use id
	lastComp *Compaction
	last     *Call

	keepOpen, keepClosed int // carried-item bounds; the drill-down keeps more

	onCall    func(*Call)       // a new call (its tool results arrive later)
	onCompact func(*Compaction) // a compaction boundary
}

func newWalker(st *XState, tbl *Table) *walker {
	if st.Tools == nil {
		st.Tools = map[string]*ToolAgg{}
	}
	if st.Files == nil {
		st.Files = map[string]*FileAgg{}
	}
	if st.Pend == nil {
		st.Pend = map[string]Pend{}
	}
	return &walker{st: st, tbl: tbl, rate: map[string]rates{}, rows: map[Key]Tokens{}, keepOpen: keepOpen, keepClosed: keepClosed}
}

func (w *walker) ratesFor(model string) rates {
	r, ok := w.rate[model]
	if !ok {
		r = w.tbl.rates(model)
		w.rate[model] = r
	}
	return r
}

// line is the sliver of a transcript line the walker reads. Content is kept raw
// and looked at only as far as needed: a tool result's text is measured, never
// decoded.
type tline struct {
	Type             string `json:"type"`
	Subtype          string `json:"subtype"`
	Timestamp        string `json:"timestamp"`
	Cwd              string `json:"cwd"`
	Effort           string `json:"effort"`
	Version          string `json:"version"`
	Entrypoint       string `json:"entrypoint"`
	PermissionMode   string `json:"permissionMode"`
	IsCompactSummary bool   `json:"isCompactSummary"`
	IsMeta           bool   `json:"isMeta"`
	CompactMetadata  *struct {
		Trigger    string `json:"trigger"`
		PreTokens  int64  `json:"preTokens"`
		PostTokens int64  `json:"postTokens"`
	} `json:"compactMetadata"`
	Message struct {
		ID         string          `json:"id"`
		Model      string          `json:"model"`
		StopReason string          `json:"stop_reason"`
		Content    json.RawMessage `json:"content"`
		Usage      *struct {
			Input         int64 `json:"input_tokens"`
			CacheCreate   int64 `json:"cache_creation_input_tokens"`
			CacheRead     int64 `json:"cache_read_input_tokens"`
			Output        int64 `json:"output_tokens"`
			CacheCreation *struct {
				E5m int64 `json:"ephemeral_5m_input_tokens"`
				E1h int64 `json:"ephemeral_1h_input_tokens"`
			} `json:"cache_creation"`
		} `json:"usage"`
	} `json:"message"`
}

var (
	tagAssistant = []byte(`"type":"assistant"`)
	tagUser      = []byte(`"type":"user"`)
	tagCompact   = []byte(`"compact_boundary"`)
	tagTitle     = []byte(`-title"`)
)

// feed reads one complete line.
func (w *walker) feed(b []byte) {
	// Most lines are bookkeeping the CLI writes for itself (api requests,
	// attachments, titles, modes), some of them large. A byte search rules them
	// out before anything is decoded; a false positive only costs a decode.
	isA := bytes.Contains(b, tagAssistant)
	isU := !isA && bytes.Contains(b, tagUser)
	isC := !isA && !isU && bytes.Contains(b, tagCompact)
	if !isA && !isU && !isC {
		if len(b) < 4096 && bytes.Contains(b, tagTitle) {
			w.title(b)
		}
		return
	}
	var ln tline
	if json.Unmarshal(b, &ln) != nil {
		return
	}
	if w.st.Cwd == "" && ln.Cwd != "" {
		w.st.Cwd = ln.Cwd
	}
	if ln.Version != "" {
		w.st.Ver = ln.Version
	}
	if ln.Entrypoint != "" {
		w.st.Entry = ln.Entrypoint
	}
	if ln.PermissionMode != "" {
		w.st.PMode = ln.PermissionMode
	}
	switch {
	case ln.Type == "assistant":
		w.assistant(&ln)
	case ln.Type == "user":
		w.user(&ln)
	case ln.Type == "system" && ln.Subtype == "compact_boundary":
		w.compact(&ln)
	}
}

// title keeps the session's name: the last rename if there is one, else the
// last generated title.
func (w *walker) title(b []byte) {
	var v struct {
		Type        string `json:"type"`
		AiTitle     string `json:"aiTitle"`
		CustomTitle string `json:"customTitle"`
	}
	if json.Unmarshal(b, &v) != nil {
		return
	}
	switch {
	case v.Type == "custom-title" && v.CustomTitle != "":
		w.st.Title, w.st.Named = clip(v.CustomTitle, 100), true
	case v.Type == "ai-title" && v.AiTitle != "" && !w.st.Named:
		w.st.Title = clip(v.AiTitle, 100)
	}
}

func parseTS(ts string) int64 {
	t, err := time.Parse(time.RFC3339, ts)
	if err != nil {
		return 0
	}
	return t.UnixMilli()
}

func (w *walker) seen(id string) bool {
	for _, x := range w.st.IDs {
		if x == id {
			return true
		}
	}
	w.st.IDs = append(w.st.IDs, id)
	if len(w.st.IDs) > recentIDs {
		w.st.IDs = w.st.IDs[len(w.st.IDs)-recentIDs:]
	}
	return false
}

type block struct {
	Type      string          `json:"type"`
	ID        string          `json:"id"`
	Name      string          `json:"name"`
	Input     json.RawMessage `json:"input"`
	ToolUseID string          `json:"tool_use_id"`
	IsError   bool            `json:"is_error"`
	Content   json.RawMessage `json:"content"`
	Text      string          `json:"text"`
}

func (w *walker) assistant(ln *tline) {
	st := w.st
	m := &ln.Message
	u := m.Usage
	if u == nil || m.Model == "" || m.Model == "<synthetic>" {
		return
	}
	at := parseTS(ln.Timestamp)
	if ln.Effort != "" {
		st.Effort = ln.Effort
	}
	var c *Call
	if m.ID == "" || !w.seen(m.ID) {
		c = w.newCall(ln, at)
	} else if w.last != nil {
		c = w.last
	}
	// Tool calls ride on their own lines of the same message.
	if !bytes.Contains(m.Content, []byte(`"tool_use"`)) {
		return
	}
	var blocks []block
	if json.Unmarshal(m.Content, &blocks) != nil {
		return
	}
	for _, bl := range blocks {
		if bl.Type != "tool_use" || bl.ID == "" {
			continue
		}
		tc := describeTool(bl.Name, bl.Input, st.Cwd)
		tc.ID, tc.At = bl.ID, at
		ta := st.Tools[bl.Name]
		if ta == nil {
			ta = &ToolAgg{}
			st.Tools[bl.Name] = ta
		}
		ta.N++
		st.Pend[bl.ID] = Pend{Tool: bl.Name, Target: tc.Target, File: tc.File, Range: tc.Range, Call: st.Calls - 1, At: at}
		if tc.File != "" && writes(bl.Name) {
			// The file changed, so the copy in context is no longer what is
			// on disk and reading it again is not a repeat.
			if fa := st.Files[tc.File]; fa != nil {
				fa.Seg = 0
			}
		}
		if c != nil && w.onCall != nil {
			c.Tools = append(c.Tools, tc)
			if w.calls == nil {
				w.calls = map[string]*Call{}
			}
			w.calls[bl.ID] = c
		}
	}
}

// newCall counts one model call: its own cost, and the cost of re-reading every
// tool result still in context.
func (w *walker) newCall(ln *tline, at int64) *Call {
	st := w.st
	m := &ln.Message
	u := m.Usage
	w5, w1 := u.CacheCreate, int64(0)
	if cc := u.CacheCreation; cc != nil && cc.E5m+cc.E1h > 0 {
		w5, w1 = cc.E5m, cc.E1h
	}
	tk := Tokens{Input: u.Input, CacheWrite5m: w5, CacheWrite1h: w1, CacheRead: u.CacheRead, Output: u.Output, Responses: 1, Carried: st.Live}
	day, dayOK := localDay(ln.Timestamp)
	defer func() {
		if dayOK {
			k := Key{Day: day, Model: m.Model}
			t := w.rows[k]
			t.Add(tk)
			w.rows[k] = t
		}
	}()
	r := w.ratesFor(m.Model)
	ctx := u.Input + u.CacheCreate + u.CacheRead
	cost := 0.0
	if r.ok {
		cost = (float64(u.Input)+float64(w5)*r.w5+float64(w1)*r.w1+float64(u.CacheRead)*r.cr)*r.in + float64(u.Output)*r.out
	} else {
		st.Unpriced++
	}
	readRate := r.in * r.cr // $ per token re-read

	var gap int64
	if st.Last > 0 && at > st.Last {
		gap = (at - st.Last) / 1000
	}
	if st.Calls == 0 {
		st.Over = ctx
		st.First = at
	}
	if at > 0 {
		st.Last = at
	}
	st.Model = m.Model
	st.Cost += cost
	if ctx > st.MaxCtx {
		st.MaxCtx = ctx
	}

	// What this call paid to carry what came before it.
	carried := float64(st.Live) * readRate
	st.Carried += carried
	st.CarryTok += st.Live
	for _, ta := range st.Tools {
		if ta.Live > 0 {
			ta.Carried += float64(ta.Live) * readRate
		}
	}
	for _, fa := range st.Files {
		if fa.Live > 0 {
			fa.Cost += float64(fa.Live) * readRate
		}
	}
	for i := range st.Open {
		st.Open[i].Later++
		st.Open[i].Carried += float64(st.Open[i].Tok) * readRate
	}
	if ctx > longCtx {
		st.Excess += float64(ctx-longCtx) * readRate
		tk.Excess = ctx - longCtx
	}

	miss := false
	cw := w5 + w1
	if st.SegN == 0 && st.Seg > 0 && r.ok {
		// The first call after a compaction writes the new, shorter context
		// back to the cache. That is the price of compacting.
		st.Rebuild += (float64(w5)*r.w5 + float64(w1)*r.w1) * r.in
	} else if st.SegN > 0 && cw >= missMin && u.CacheRead*2 < ctx {
		miss = true
		st.MissN++
		tk.MissW5, tk.MissW1 = w5, w1
		if r.ok {
			st.Miss += (float64(w5)*(r.w5-r.cr) + float64(w1)*(r.w1-r.cr)) * r.in
		}
		ttl := int64(300)
		if w1 > 0 {
			ttl = 3600
		}
		if gap >= ttl {
			st.MissIdle++
		}
		if cw > st.MissTop {
			st.MissTop, st.MissAt, st.MissGap = cw, st.Calls, gap
		}
	}

	c := &Call{
		Index: st.Calls, Turn: st.Turns, Seg: st.Seg, At: at, Model: m.Model, Effort: st.Effort,
		Stop: m.StopReason, Tokens: tk, Context: ctx, Cost: cost, Priced: r.ok,
		Carried: carried, Live: st.Live, Miss: miss, Gap: gap, Mode: st.PMode,
	}
	if st.SegN == 0 && st.Seg > 0 {
		c.Compact = w.lastComp
		if c.Compact == nil {
			c.Compact = &Compaction{} // the boundary was read in an earlier scan
		}
		w.lastComp = nil
	}
	st.Calls++
	st.SegN++
	if st.SegN > st.SegMax {
		st.SegMax = st.SegN
	}
	w.last = c
	if w.onCall != nil {
		w.onCall(c)
	}
	return c
}

func (w *walker) user(ln *tline) {
	if ln.IsCompactSummary {
		return
	}
	raw := ln.Message.Content
	if len(raw) == 0 {
		return
	}
	if raw[0] == '"' {
		if !ln.IsMeta {
			var s string
			if json.Unmarshal(raw, &s) == nil {
				w.prompt(s)
			}
		}
		return
	}
	if raw[0] != '[' {
		return
	}
	var blocks []block
	if json.Unmarshal(raw, &blocks) != nil {
		return
	}
	at := parseTS(ln.Timestamp)
	prompted := false
	for _, bl := range blocks {
		switch bl.Type {
		case "tool_result":
			w.result(bl, at)
		case "text":
			if !prompted && !ln.IsMeta {
				prompted = w.prompt(bl.Text)
			}
		}
	}
}

// prompt counts a turn, and learns what kind of session this is from the first.
func (w *walker) prompt(s string) bool {
	st := w.st
	t := strings.TrimSpace(s)
	switch {
	case strings.HasPrefix(t, "<kunai-review"):
		if st.Kind == "" {
			st.Kind = "review"
		}
	case strings.HasPrefix(t, "<loop-iteration"):
		if st.Kind == "" {
			st.Kind = "loop"
		}
	case t == "", strings.HasPrefix(t, "<"):
		// Harness boilerplate (command echoes, local command output), not a turn.
		return false
	}
	if st.Kind == "" {
		st.Kind = "normal"
	}
	st.Turns++
	return true
}

// resultTokens estimates a tool result's size in tokens from its raw JSON, at
// four bytes a token. Images are counted at a flat rate, since their base64 is
// many times larger than what they cost.
func resultTokens(raw json.RawMessage) (tok, size int64) {
	size = int64(len(raw))
	if len(raw) == 0 {
		return 0, 0
	}
	if raw[0] == '[' && bytes.Contains(raw, []byte(`"image"`)) {
		var parts []struct {
			Type string `json:"type"`
			Text string `json:"text"`
		}
		if json.Unmarshal(raw, &parts) == nil {
			size = 0
			for _, p := range parts {
				if p.Type == "image" {
					tok += imageTokens
				} else {
					size += int64(len(p.Text))
					tok += int64(len(p.Text)) / 4
				}
			}
			return tok, size
		}
	}
	return size / 4, size
}

func (w *walker) result(bl block, at int64) {
	st := w.st
	p, ok := st.Pend[bl.ToolUseID]
	if !ok {
		return
	}
	delete(st.Pend, bl.ToolUseID)
	tok, size := resultTokens(bl.Content)

	ta := st.Tools[p.Tool]
	if ta == nil {
		ta = &ToolAgg{}
		st.Tools[p.Tool] = ta
	}
	ta.Tok += tok
	ta.Live += tok
	if bl.IsError {
		ta.Err++
	}
	st.Live += tok

	// An image is left out: a screenshot read again is almost always a new
	// screenshot written to the same name, which no transcript can tell apart.
	if p.File != "" && (p.Tool == "Read" || p.Tool == "NotebookRead") && !bl.IsError && !isImage(p.File) {
		fa := st.Files[p.File]
		if fa == nil {
			fa = &FileAgg{}
			st.Files[p.File] = fa
		}
		fa.Reads++
		fa.Tok += tok
		if fa.Seg == st.Seg+1 && fa.Range == p.Range {
			// Already in context: this copy is the waste, written to the cache
			// once more and then carried beside the first.
			fa.Rep++
			fa.RepTok += tok
			fa.Live += tok
			if r := w.ratesFor(st.Model); r.ok {
				fa.Cost += float64(tok) * r.w5 * r.in
			}
		}
		fa.Seg = st.Seg + 1
		fa.Range = p.Range
	}

	w.keepItem(Item{Call: p.Call, Seg: st.Seg, Tool: p.Tool, Target: p.Target, Tok: tok})

	if c := w.calls[bl.ToolUseID]; c != nil {
		for i := range c.Tools {
			if c.Tools[i].ID == bl.ToolUseID {
				t := &c.Tools[i]
				t.ResultTok, t.ResultSize, t.Error, t.ResultAt, t.Done = tok, size, bl.IsError, at, true
			}
		}
		delete(w.calls, bl.ToolUseID)
	}
}

// keepItem offers a result to the open segment's candidates, keeping the
// largest. Within one segment, a bigger result arriving later can still be
// outweighed by a smaller one carried for longer; the bound is generous enough
// that the ones worth reporting survive.
func (w *walker) keepItem(it Item) {
	st := w.st
	if it.Tok < 500 {
		return
	}
	if len(st.Open) < w.keepOpen {
		st.Open = append(st.Open, it)
		return
	}
	min := 0
	for i := range st.Open {
		if st.Open[i].Tok < st.Open[min].Tok {
			min = i
		}
	}
	if it.Tok > st.Open[min].Tok {
		st.Open[min] = it
	}
}

func (w *walker) compact(ln *tline) {
	st := w.st
	st.Comp++
	st.Seg++
	st.SegN = 0
	st.Live = 0
	for _, ta := range st.Tools {
		ta.Live = 0
	}
	for _, fa := range st.Files {
		fa.Live = 0
	}
	st.Done = append(st.Done, st.Open...)
	st.Open = nil
	sortItems(st.Done)
	if len(st.Done) > w.keepClosed {
		st.Done = st.Done[:w.keepClosed]
	}
	c := &Compaction{At: parseTS(ln.Timestamp), Call: st.Calls}
	if md := ln.CompactMetadata; md != nil {
		c.Trigger, c.Pre, c.Post = md.Trigger, md.PreTokens, md.PostTokens
	}
	w.lastComp = c
	if w.onCompact != nil {
		w.onCompact(c)
	}
}

func sortItems(items []Item) {
	sort.Slice(items, func(i, j int) bool { return items[i].Carried > items[j].Carried })
}

// trim bounds what a session keeps before it is written to the index.
func (st *XState) trim() {
	if len(st.Files) > keepFiles {
		type kv struct {
			k string
			v *FileAgg
		}
		all := make([]kv, 0, len(st.Files))
		for k, v := range st.Files {
			all = append(all, kv{k, v})
		}
		// Keep what is worth reporting (repeats), then what can still become a
		// repeat (read in the open segment), then the most read.
		sort.Slice(all, func(i, j int) bool {
			a, b := all[i].v, all[j].v
			if a.Cost != b.Cost {
				return a.Cost > b.Cost
			}
			ao, bo := a.Seg == st.Seg+1, b.Seg == st.Seg+1
			if ao != bo {
				return ao
			}
			return a.Reads > b.Reads
		})
		st.Files = make(map[string]*FileAgg, keepFiles)
		for _, e := range all[:keepFiles] {
			st.Files[e.k] = e.v
		}
	}
	// A tool call whose result never came (an interrupted turn) would sit here
	// for ever; anything older than the last hundred calls is not coming back.
	for id, p := range st.Pend {
		if st.Calls-p.Call > 100 {
			delete(st.Pend, id)
		}
	}
	if len(st.Tools) == 0 {
		st.Tools = nil
	}
	if len(st.Files) == 0 {
		st.Files = nil
	}
	if len(st.Pend) == 0 {
		st.Pend = nil
	}
}

// toolInput is the sliver of a tool's input that names what it touched.
type toolInput struct {
	FilePath     string `json:"file_path"`
	NotebookPath string `json:"notebook_path"`
	Path         string `json:"path"`
	Command      string `json:"command"`
	Pattern      string `json:"pattern"`
	SubagentType string `json:"subagent_type"`
	Description  string `json:"description"`
	URL          string `json:"url"`
	Query        string `json:"query"`
	Offset       any    `json:"offset"`
	Limit        any    `json:"limit"`
}

func isImage(p string) bool {
	switch strings.ToLower(filepath.Ext(p)) {
	case ".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".heic", ".avif", ".pdf":
		return true
	}
	return false
}

// writes reports whether a tool changes the file it names.
func writes(tool string) bool {
	switch tool {
	case "Edit", "MultiEdit", "Write", "NotebookEdit":
		return true
	}
	return false
}

// describeTool labels a tool call by what it touched. The label is for this
// machine's own screen; the export uses only the structured fields, never it.
func describeTool(name string, raw json.RawMessage, cwd string) ToolCall {
	tc := ToolCall{Name: name}
	var in toolInput
	_ = json.Unmarshal(raw, &in)
	fp := in.FilePath
	if fp == "" {
		fp = in.NotebookPath
	}
	switch {
	case fp != "":
		tc.File = relTo(fp, cwd)
		tc.Target = tc.File
		if in.Offset != nil || in.Limit != nil {
			tc.Range = fmt.Sprint(in.Offset, ":", in.Limit)
		}
	case in.Command != "":
		tc.Command = CommandName(in.Command)
		tc.Target = clip(oneLine(in.Command), 80)
	case in.SubagentType != "" || (name == "Task" || name == "Agent"):
		tc.Agent = in.SubagentType
		if tc.Agent == "" {
			tc.Agent = "general-purpose"
		}
		tc.Target = clip(tc.Agent+": "+oneLine(in.Description), 80)
	case in.Pattern != "":
		tc.Target = clip(in.Pattern, 80)
		if in.Path != "" {
			tc.Target = clip(in.Pattern+" in "+relTo(in.Path, cwd), 80)
		}
	case in.URL != "":
		tc.Target = clip(in.URL, 80)
	case in.Query != "":
		tc.Target = clip(in.Query, 80)
	case in.Path != "":
		tc.Target = relTo(in.Path, cwd)
	}
	return tc
}

// CommandName is the program a shell command runs: the base name of its first
// word, and nothing after it. Environment assignments and a leading `cd dir &&`
// are skipped, since the program is what follows them.
func CommandName(cmd string) string {
	for _, part := range strings.Split(cmd, "&&") {
		f := shellWords(part)
		for len(f) > 0 && strings.Contains(f[0], "=") && !strings.HasPrefix(f[0], "=") {
			f = f[1:]
		}
		if len(f) == 0 {
			continue
		}
		if f[0] == "cd" {
			continue
		}
		name := path.Base(f[0])
		// Only something shaped like a program name survives: lower case,
		// short, name characters. Anything else (a subshell, a redirect, a
		// word that only lands first because of a typo) could be part of an
		// argument, and an argument is never reported.
		ok := name != "" && name != "." && len(name) <= 32
		for _, r := range name {
			if !(r == '-' || r == '_' || r == '.' || r == '+' || r >= '0' && r <= '9' || r >= 'a' && r <= 'z') {
				ok = false
				break
			}
		}
		if ok {
			return name
		}
		return ""
	}
	return ""
}

// shellWords splits a command into words the way a shell would for its
// first few: spaces separate, quotes group.
func shellWords(s string) []string {
	var out []string
	var cur strings.Builder
	var quote rune
	in := false
	for _, r := range s {
		switch {
		case quote != 0:
			if r == quote {
				quote = 0
			} else {
				cur.WriteRune(r)
			}
		case r == '"' || r == '\'':
			quote, in = r, true
		case r == ' ' || r == '\t' || r == '\n':
			if in {
				out = append(out, cur.String())
				cur.Reset()
				in = false
				if len(out) >= 8 {
					return out
				}
			}
		default:
			cur.WriteRune(r)
			in = true
		}
	}
	if in {
		out = append(out, cur.String())
	}
	return out
}

func relTo(p, cwd string) string {
	if cwd != "" {
		if r, err := filepath.Rel(cwd, p); err == nil && !strings.HasPrefix(r, "..") {
			return r
		}
	}
	if home, err := os.UserHomeDir(); err == nil && strings.HasPrefix(p, home+"/") {
		return "~/" + strings.TrimPrefix(p, home+"/")
	}
	return p
}

func oneLine(s string) string {
	if i := strings.IndexByte(s, '\n'); i >= 0 {
		s = s[:i]
	}
	return strings.TrimSpace(s)
}

func clip(s string, n int) string {
	if len(s) <= n {
		return s
	}
	r := []rune(s)
	if len(r) <= n {
		return s
	}
	return string(r[:n-1]) + "…"
}

// walkFile feeds a transcript to a walker from a byte offset and returns the
// offset of the end of the last COMPLETE line. A transcript being written to
// usually ends mid-line; stopping short of that line makes the resume exact.
func walkFile(path string, from int64, w *walker) (int64, error) {
	f, err := os.Open(path)
	if err != nil {
		return from, err
	}
	defer f.Close()
	if from > 0 {
		if _, err := f.Seek(from, io.SeekStart); err != nil {
			return from, err
		}
	}
	br := bufio.NewReaderSize(f, 1<<20)
	off := from
	var long []byte
	split := false // the current line is longer than the buffer
	for {
		chunk, err := br.ReadSlice('\n')
		if err == bufio.ErrBufferFull {
			long = append(long, chunk...)
			split = true
			continue
		}
		if err != nil {
			// EOF, possibly after a partial line: leave it for next time.
			return off, nil
		}
		ln := chunk
		if split {
			long = append(long, chunk...)
			ln = long
		}
		off += int64(len(ln))
		w.feed(ln)
		if split {
			split = false
			long = long[:0]
			if cap(long) > 8<<20 {
				long = nil // do not hold a huge buffer for the rest of the file
			}
		}
	}
}
