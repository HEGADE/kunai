package usagestats

// One session, call by call.
//
// This is the only part of X-ray that reads a transcript outside the usage
// scan, and it does so on demand, for the one session somebody opened, keeping
// nothing: the call-by-call record would be a row per model call for ever,
// which is exactly the kind of store the index exists to avoid.

import (
	"errors"
	"sort"
	"sync"
	"time"
)

// SessionX is one session's drill-down.
type SessionX struct {
	SessionXR
	Turns    int           `json:"turns"`
	Spend    float64       `json:"spend_all_time"`
	Timeline []Point       `json:"timeline"`
	Bucket   int           `json:"bucket"` // calls per timeline point
	Carried  []CarriedItem `json:"carried_items"`
	Tools    []ToolRoll    `json:"tools"`
	Files    []FileRoll    `json:"files"`
	Agents   []AgentRoll   `json:"agents"`
	Compacts []Compaction  `json:"compactions"`
	Findings []Finding     `json:"findings"`
	// Misses is how many calls rebuilt the cache over the session's life:
	// a timeline point marks a run of calls, so its flags undercount this.
	Misses int   `json:"misses"`
	TookMS int64 `json:"took_ms"`
}

// CarriedItem is a tool result and what re-reading it cost, in the wire's
// spelling (the index spells the same record tersely).
type CarriedItem struct {
	Call    int     `json:"call"` // the call that asked for it, 0-based
	Tool    string  `json:"tool"`
	Target  string  `json:"target,omitempty"`
	Tokens  int64   `json:"tokens"`
	Later   int     `json:"later_calls"`
	Carried float64 `json:"carried"`
}

// Point is a run of consecutive calls on the timeline.
type Point struct {
	Call    int     `json:"call"` // first call in the run, 0-based
	N       int     `json:"n"`
	At      int64   `json:"at"`
	Context int64   `json:"context"` // the largest in the run
	Cost    float64 `json:"cost"`
	Carried float64 `json:"carried"`
	Tool    string  `json:"tool,omitempty"` // the tool the run used most
	Miss    bool    `json:"miss,omitempty"`
	Compact bool    `json:"compact,omitempty"` // a compaction came right before it
}

// FileRoll is one file's reads in the session.
type FileRoll struct {
	Path    string  `json:"path"`
	Reads   int     `json:"reads"`
	Repeats int     `json:"repeats"`
	Tokens  int64   `json:"tokens"`
	Cost    float64 `json:"repeat_cost"`
}

// AgentRoll is one subagent the session ran.
type AgentRoll struct {
	ID      string  `json:"id"`
	Type    string  `json:"type"`
	Calls   int     `json:"calls"`
	Cost    float64 `json:"cost"`
	Carried float64 `json:"carried"`
	MaxCtx  int64   `json:"max_context"`
}

// maxPoints bounds the timeline: past it, consecutive calls are merged.
const maxPoints = 1200

// ErrNoSession is a session the index does not know.
var ErrNoSession = errors.New("no such session in the index")

var detailCache struct {
	sync.Mutex
	key string
	val *SessionX
}

// Session reads one session's transcript and its subagents' and returns the
// drill-down. The last one is kept in memory, so opening it twice is free.
func (c *Collector) Session(id string) (*SessionX, error) {
	c.mu.Lock()
	var main string
	var mainSt *fileState
	var agents []*fileState
	for p, fs := range c.files {
		if fs.X == nil {
			continue
		}
		if fs.X.Parent == "" && fs.X.Sess == id {
			main, mainSt = p, fs
		} else if fs.X.Parent == id {
			agents = append(agents, fs)
		}
	}
	c.mu.Unlock()
	if mainSt == nil {
		return nil, ErrNoSession
	}
	key := main + "@" + itoa64(mainSt.Size)
	detailCache.Lock()
	if detailCache.key == key {
		v := detailCache.val
		detailCache.Unlock()
		return v, nil
	}
	detailCache.Unlock()

	start := time.Now()
	x := &XState{Sess: id, Acct: mainSt.X.Acct}
	w := newWalker(x, c.tbl)
	w.keepOpen, w.keepClosed = 40, 40
	var calls []*Call
	var compacts []Compaction
	compactAt := map[int]bool{}
	w.onCall = func(cl *Call) { calls = append(calls, cl) }
	w.onCompact = func(cp *Compaction) {
		compacts = append(compacts, *cp)
		compactAt[cp.Call] = true
	}
	if _, err := walkFile(main, 0, w); err != nil {
		return nil, err
	}

	out := &SessionX{Turns: x.Turns}
	proj := ProjectOf(x.Cwd)
	out.SessionXR = SessionXR{
		ID: id, Title: x.Title, Project: proj, Kind: orNormal(x.Kind), Account: x.Acct, Model: x.Model,
		Cost: x.Cost, Calls: x.Calls, MaxCtx: x.MaxCtx, Comp: x.Comp, Carried: x.Carried, Last: x.Last, Overhead: x.Over,
	}
	out.Spend = x.Cost
	out.Misses = x.MissN
	out.Compacts = compacts
	if out.Compacts == nil {
		out.Compacts = []Compaction{}
	}

	// The timeline.
	bucket := 1
	if len(calls) > maxPoints {
		bucket = (len(calls) + maxPoints - 1) / maxPoints
	}
	out.Bucket = bucket
	out.Timeline = make([]Point, 0, len(calls)/bucket+1)
	for i := 0; i < len(calls); i += bucket {
		end := i + bucket
		if end > len(calls) {
			end = len(calls)
		}
		pt := Point{Call: i, N: end - i, At: calls[i].At}
		use := map[string]int{}
		for j := i; j < end; j++ {
			cl := calls[j]
			if cl.Context > pt.Context {
				pt.Context = cl.Context
			}
			pt.Cost += cl.Cost
			pt.Carried += cl.Carried
			pt.Miss = pt.Miss || cl.Miss
			pt.Compact = pt.Compact || compactAt[j]
			for _, t := range cl.Tools {
				use[t.Name]++
			}
		}
		best := 0
		for name, n := range use {
			if n > best || (n == best && name < pt.Tool) {
				pt.Tool, best = name, n
			}
		}
		out.Timeline = append(out.Timeline, pt)
	}

	// The biggest carried results.
	items := append(append([]Item{}, x.Done...), x.Open...)
	sortItems(items)
	if len(items) > 25 {
		items = items[:25]
	}
	out.Carried = make([]CarriedItem, 0, len(items))
	for _, it := range items {
		out.Carried = append(out.Carried, CarriedItem{Call: it.Call, Tool: it.Tool, Target: it.Target, Tokens: it.Tok, Later: it.Later, Carried: it.Carried})
	}

	for name, ta := range x.Tools {
		out.Tools = append(out.Tools, ToolRoll{Name: name, Calls: ta.N, Errors: ta.Err, Tokens: ta.Tok, Carried: ta.Carried})
	}
	sort.Slice(out.Tools, func(i, j int) bool { return out.Tools[i].Carried > out.Tools[j].Carried })
	for path, fa := range x.Files {
		if fa.Reads < 2 {
			continue
		}
		out.Files = append(out.Files, FileRoll{Path: path, Reads: fa.Reads, Repeats: fa.Rep, Tokens: fa.Tok, Cost: fa.Cost})
	}
	sort.Slice(out.Files, func(i, j int) bool {
		if out.Files[i].Cost != out.Files[j].Cost {
			return out.Files[i].Cost > out.Files[j].Cost
		}
		return out.Files[i].Reads > out.Files[j].Reads
	})
	if len(out.Files) > 30 {
		out.Files = out.Files[:30]
	}

	// Subagents come from the index; their summaries are enough here.
	// The drill-down is the session's whole life, so its findings are too.
	s := &session{x: x, wCalls: int64(x.Calls), wCarried: x.Carried, wMiss: x.Miss, wExcess: x.Excess, span: "in all"}
	for _, fs := range agents {
		a := fs.X
		cost := 0.0
		for _, r := range fs.Rows {
			cst, _ := c.tbl.Cost(r.Model, r.Tokens)
			cost += cst
		}
		s.agents = append(s.agents, a)
		s.agentC += cost
		out.Agents = append(out.Agents, AgentRoll{ID: a.Sess, Type: a.Agent, Calls: a.Calls, Cost: cost, Carried: a.Carried, MaxCtx: a.MaxCtx})
	}
	sort.Slice(out.Agents, func(i, j int) bool { return out.Agents[i].Cost > out.Agents[j].Cost })
	out.SessionXR.Agents = len(out.Agents)
	out.Spend += s.agentC

	out.Findings = sessionFindings(id, sessionLabel(x, proj), sessionLabel(x, proj), proj, x, s, c.tbl)
	sort.Slice(out.Findings, func(i, j int) bool { return out.Findings[i].Dollars > out.Findings[j].Dollars })
	if out.Findings == nil {
		out.Findings = []Finding{}
	}
	if out.Tools == nil {
		out.Tools = []ToolRoll{}
	}
	if out.Files == nil {
		out.Files = []FileRoll{}
	}
	if out.Agents == nil {
		out.Agents = []AgentRoll{}
	}
	out.TookMS = time.Since(start).Milliseconds()

	detailCache.Lock()
	detailCache.key, detailCache.val = key, out
	detailCache.Unlock()
	return out, nil
}

func orNormal(k string) string {
	if k == "" {
		return "normal"
	}
	return k
}

func itoa64(n int64) string {
	if n == 0 {
		return "0"
	}
	neg := n < 0
	if neg {
		n = -n
	}
	var b [20]byte
	i := len(b)
	for n > 0 {
		i--
		b[i] = byte('0' + n%10)
		n /= 10
	}
	if neg {
		i--
		b[i] = '-'
	}
	return string(b[i:])
}
