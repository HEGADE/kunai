package usagestats

// Handing calls to something outside the scan, for the export.
//
// The scan reads every new byte of every transcript exactly once, so it is
// also the cheapest place to see each model call as it arrives: nothing is
// re-read and nothing new wakes the disk. When nobody wants the calls (the
// export is off, which is the default) the walker does not even collect them.

// Meta says whose calls these are.
type Meta struct {
	Session string // the transcript's own id: a session's, or a subagent's
	Parent  string // for a subagent, the session that ran it
	Agent   string // for a subagent, its type
	Account string
	Cwd     string
	Kind    string
	Version string // the CLI's
	Entry   string // sdk-cli (started by kunai) or cli (a terminal)
}

func metaOf(x *XState) Meta {
	return Meta{Session: x.Sess, Parent: x.Parent, Agent: x.Agent, Account: x.Acct, Cwd: x.Cwd,
		Kind: orNormal(x.Kind), Version: x.Ver, Entry: x.Entry}
}

// CallSink receives the calls a scan read.
type CallSink interface {
	// Wants reports whether calls should be collected at all.
	Wants() bool
	// Held returns the calls of a transcript still waiting for a tool's
	// result, so the walker can fill them in when the result arrives in this
	// scan. It may return nil.
	Held(session string) map[string]*Call
	// Calls hands over what a scan of one transcript read: the new calls, and
	// the held map as the walk left it (a result that arrived was removed).
	Calls(m Meta, held map[string]*Call, calls []*Call)
}

// SetSink installs the receiver for calls read by later scans.
func (c *Collector) SetSink(s CallSink) {
	c.mu.Lock()
	c.sink = s
	c.mu.Unlock()
}

// CallCounts reports how many calls the index has read from each transcript,
// keyed by its session id.
func (c *Collector) CallCounts() map[string]int {
	c.mu.Lock()
	defer c.mu.Unlock()
	out := make(map[string]int, len(c.files))
	for _, fs := range c.files {
		if fs.X != nil && fs.X.Sess != "" {
			out[fs.X.Sess] = fs.X.Calls
		}
	}
	return out
}

// WalkAll reads every transcript in the index from its start and hands each
// one's calls to fn, one transcript at a time. It is the deliberate,
// expensive path ("send past history"), never run on its own. stop is
// checked between transcripts.
func (c *Collector) WalkAll(fn func(m Meta, calls []*Call), stop func() bool) {
	c.mu.Lock()
	paths := make([]string, 0, len(c.files))
	for p, fs := range c.files {
		if fs.X != nil {
			paths = append(paths, p)
		}
	}
	files := c.files
	c.mu.Unlock()
	for _, p := range paths {
		if stop != nil && stop() {
			return
		}
		fs := files[p]
		x := &XState{Sess: fs.X.Sess, Parent: fs.X.Parent, Agent: fs.X.Agent, Acct: fs.X.Acct}
		w := newWalker(x, c.tbl)
		var calls []*Call
		w.onCall = func(cl *Call) { calls = append(calls, cl) }
		if _, err := walkFile(p, 0, w); err != nil {
			continue
		}
		fn(metaOf(x), calls)
	}
}

// LatestCall reads the most recently active session small enough to read in
// a moment and returns its last call, for showing somebody exactly what one
// exported event holds. ok is false when there is none.
func (c *Collector) LatestCall(maxBytes int64) (Meta, *Call, bool) {
	c.mu.Lock()
	var best string
	var bestAt int64
	for p, fs := range c.files {
		if fs.X == nil || fs.X.Parent != "" || fs.Size > maxBytes || fs.X.Calls == 0 {
			continue
		}
		if fs.X.Last > bestAt {
			best, bestAt = p, fs.X.Last
		}
	}
	var prev *XState
	if best != "" {
		prev = c.files[best].X
	}
	c.mu.Unlock()
	if best == "" {
		return Meta{}, nil, false
	}
	x := &XState{Sess: prev.Sess, Acct: prev.Acct}
	w := newWalker(x, c.tbl)
	// The latest call that used a tool, so every kind of field shows; the
	// latest call of all when none did.
	var calls []*Call
	w.onCall = func(cl *Call) { calls = append(calls, cl) }
	if _, err := walkFile(best, 0, w); err != nil || len(calls) == 0 {
		return Meta{}, nil, false
	}
	for i := len(calls) - 1; i >= 0; i-- {
		if t := calls[i].Tools; len(t) > 0 && t[0].Done {
			return metaOf(x), calls[i], true
		}
	}
	return metaOf(x), calls[len(calls)-1], true
}
