package usagestats

import (
	"encoding/json"
	"os"
	"path/filepath"
	"runtime"
	"sort"
	"strings"
	"sync"
	"time"
)

// The incremental index.
//
// A first scan of a real corpus takes tens of seconds; every scan after it takes
// milliseconds, because a transcript only ever grows and the index remembers how
// far into each one it has already read. What is stored per file is the offset
// plus the (day, model) rows derived from everything before it -- never the
// transcript's own bytes -- so the index stays a few hundred KB against gigabytes
// of source.
//
// The offset is validated against the file's size on every pass. A file that
// SHRANK was replaced rather than appended to (the account-switch copy does this,
// and so does a `/usage` poll's transcript being deleted), so its offset is
// meaningless and it is rescanned from zero. Trusting a stale offset there would
// silently attribute one session's spend to another's bytes.

// fileState is one transcript's place in the index.
type fileState struct {
	Size int64   `json:"size"`
	Off  int64   `json:"off"`
	Rows []Row   `json:"rows"`
	X    *XState `json:"x,omitempty"`
}

// indexVersion changes whenever what a scan derives changes, so an index built
// by an older binary is rebuilt rather than trusted. 2: a model call is a
// message id rather than a line (lines over-counted), subagent transcripts are
// read, and X-ray state rides along.
const indexVersion = 2

// indexFile is the persisted index: the per-file state plus what it was built
// with. Prices are applied as the calls are read, so a different price table
// means a different index.
type indexFile struct {
	V       int                   `json:"v"`
	Pricing string                `json:"pricing,omitempty"`
	Files   map[string]*fileState `json:"files"`
}

// Collector owns the index and the report built from it.
type Collector struct {
	path  string // where the index persists
	roots func() []Root
	tbl   *Table // built-in rates plus this machine's own overrides

	mu       sync.Mutex
	files    map[string]*fileState
	report   *Report
	scanning bool
	scanned  time.Time
	saved    time.Time
	dirty    bool // the in-memory index differs from the file

	// afterScan, when set, is told which files grew in a scan. It runs on the
	// scanning goroutine, after the index is updated and without the lock held.
	afterScan func(map[string]*fileState)
	sink      CallSink

	// Measurements of the last scan, for the report and for whoever is asking
	// whether this is fast enough.
	lastScan  time.Duration
	lastBytes int64
	lastWrite int64
}

// Root is one account's transcripts folder, named so a report can say which
// account spent what.
type Root struct {
	Name string
	Dir  string
}

// New builds a collector. roots is a function rather than a slice because the
// account list can change under a running server (an account added from the app),
// and a usage page that never sees the new account's spend would be wrong in a
// way nobody would think to check.
func New(dataDir string, roots func() []Root) *Collector {
	c := &Collector{roots: roots, files: map[string]*fileState{}, tbl: LoadTable(dataDir)}
	if dataDir != "" {
		c.path = filepath.Join(dataDir, "usage-index.json")
		c.load()
	}
	return c
}

func (c *Collector) load() {
	b, err := os.ReadFile(c.path)
	if err != nil {
		return
	}
	var idx indexFile
	if json.Unmarshal(b, &idx) != nil || idx.V != indexVersion || idx.Pricing != c.tbl.fingerprint || idx.Files == nil {
		// An older or differently priced index: rebuild from the transcripts,
		// which are the real record.
		c.dirty = true
		return
	}
	c.files = idx.Files
}

// minSaveGap is the least time between two writes of the index. A scan runs at
// most once a minute anyway; this holds even if something calls Refresh in a
// tight loop, because the index is the one thing here that touches the disk.
const minSaveGap = time.Minute

// save writes the index if, and only if, it changed: one atomic write (a temp
// file renamed over the old one), never one per event and never on an idle
// pass. The caller holds the lock.
func (c *Collector) save(force bool) {
	if c.path == "" || !c.dirty {
		return
	}
	if !force && !c.saved.IsZero() && time.Since(c.saved) < minSaveGap {
		return // the next scan after the gap writes it
	}
	b, err := json.Marshal(indexFile{V: indexVersion, Pricing: c.tbl.fingerprint, Files: c.files})
	if err != nil {
		return
	}
	tmp := c.path + ".tmp"
	if os.WriteFile(tmp, b, 0o600) == nil && os.Rename(tmp, c.path) == nil {
		c.dirty = false
		c.saved = time.Now()
		c.lastWrite = int64(len(b))
	}
}

// Flush writes a pending index change now, for shutdown.
func (c *Collector) Flush() {
	if c == nil {
		return
	}
	c.mu.Lock()
	defer c.mu.Unlock()
	c.save(true)
}

// Status is what a client learns while a scan is still running.
type Status struct {
	Scanning  bool  `json:"scanning"`
	ScannedAt int64 `json:"scanned_at,omitempty"`
}

// Report returns the last computed report, which is nil until the first scan
// finishes, plus whether one is running now.
func (c *Collector) Report() (*Report, Status) {
	c.mu.Lock()
	defer c.mu.Unlock()
	st := Status{Scanning: c.scanning}
	if !c.scanned.IsZero() {
		st.ScannedAt = c.scanned.UnixMilli()
	}
	return c.report, st
}

// Stale reports whether the report is old enough to be worth rebuilding.
func (c *Collector) Stale(d time.Duration) bool {
	c.mu.Lock()
	defer c.mu.Unlock()
	return !c.scanning && (c.report == nil || time.Since(c.scanned) > d)
}

// Refresh brings the index up to date and rebuilds the report. It is safe to
// call concurrently: a second caller returns immediately rather than scanning the
// same gigabytes twice.
func (c *Collector) Refresh() {
	c.mu.Lock()
	if c.scanning {
		c.mu.Unlock()
		return
	}
	c.scanning = true
	// Copy the index out, scan without the lock held, then merge back. A first
	// scan runs for seconds and holding the mutex through it would block every
	// read of the previous report -- turning "the page is a little stale" into
	// "the page hangs".
	snapshot := make(map[string]*fileState, len(c.files))
	for k, v := range c.files {
		snapshot[k] = v
	}
	roots := c.roots()
	after := c.afterScan
	sink := c.sink
	c.mu.Unlock()
	if sink != nil && !sink.Wants() {
		sink = nil
	}

	start := time.Now()
	fresh, grew, read := scanRoots(roots, snapshot, c.tbl, sink)
	report := build(fresh, c.tbl)
	took := time.Since(start)

	c.mu.Lock()
	changed := len(grew) > 0 || len(fresh) != len(snapshot)
	c.files = fresh
	c.report = report
	c.scanned = time.Now()
	c.scanning = false
	c.lastScan, c.lastBytes = took, read
	if changed {
		c.dirty = true
	}
	c.save(false)
	c.mu.Unlock()

	if after != nil && len(grew) > 0 {
		after(grew)
	}
}

// ScanStats is how the last scan went: how long it took, how many transcript
// bytes it read, and how big the index was when last written.
type ScanStats struct {
	Took       time.Duration
	Read       int64
	IndexBytes int64
	Files      int
}

// LastScan reports the last scan's measurements.
func (c *Collector) LastScan() ScanStats {
	c.mu.Lock()
	defer c.mu.Unlock()
	return ScanStats{Took: c.lastScan, Read: c.lastBytes, IndexBytes: c.lastWrite, Files: len(c.files)}
}

// scanRoots walks every account's transcripts, reading only what is new in each,
// several files at once. It returns the new index, the files that grew, and how
// many bytes were read.
//
// The returned index contains ONLY the files still on disk, so a transcript that
// has gone (deleted, or its account removed) drops out rather than lingering as
// spend that can never be corrected. The `/usage` poll deletes one of these every
// minute, so this is a live case rather than a hypothetical.
func scanRoots(roots []Root, index map[string]*fileState, tbl *Table, sink CallSink) (map[string]*fileState, map[string]*fileState, int64) {
	list := transcripts(roots)
	out := make(map[string]*fileState, len(list))
	grew := map[string]*fileState{}
	var read int64

	type job struct {
		t  transcript
		st *fileState
	}
	type done struct {
		path string
		st   *fileState
		grew bool
		read int64
	}
	var jobs []job
	for _, t := range list {
		info, err := os.Stat(t.path)
		if err != nil {
			continue
		}
		st := index[t.path]
		if st == nil || info.Size() < st.Size {
			// New, or rewritten shorter than we had read: start over.
			st = &fileState{}
		}
		if info.Size() == st.Size {
			out[t.path] = st
			continue // nothing appended since the last pass
		}
		jobs = append(jobs, job{t, st})
	}
	// The biggest first, so the long pole starts at once rather than last.
	sort.Slice(jobs, func(i, j int) bool { return jobs[i].t.size > jobs[j].t.size })

	workers := runtime.GOMAXPROCS(0)
	if workers > len(jobs) {
		workers = len(jobs)
	}
	in := make(chan job)
	res := make(chan done)
	var wg sync.WaitGroup
	for i := 0; i < workers; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for j := range in {
				st, n, err := scanOne(j.t, j.st, tbl, sink)
				res <- done{j.t.path, st, err == nil, n}
			}
		}()
	}
	go func() {
		for _, j := range jobs {
			in <- j
		}
		close(in)
		wg.Wait()
		close(res)
	}()
	for d := range res {
		out[d.path] = d.st
		read += d.read
		if d.grew {
			grew[d.path] = d.st
		}
	}
	return out, grew, read
}

// scanOne reads what is new in one transcript. The state passed in is never
// modified: a scan that fails half way must leave the index as it was.
func scanOne(t transcript, prev *fileState, tbl *Table, sink CallSink) (*fileState, int64, error) {
	var x XState
	if prev.X != nil {
		// A deep copy through JSON: the state is small, and sharing its maps
		// with the old index would let a failed scan corrupt it.
		b, _ := json.Marshal(prev.X)
		_ = json.Unmarshal(b, &x)
	} else {
		x = XState{Sess: t.session, Parent: t.parent, Acct: t.account}
		if t.parent != "" {
			x.Agent = subagentType(t.path)
		}
	}
	x.Acct = t.account
	w := newWalker(&x, tbl)
	var calls []*Call
	if sink != nil {
		w.calls = sink.Held(t.session)
		w.onCall = func(c *Call) { calls = append(calls, c) }
	}
	off, err := walkFile(t.path, prev.Off, w)
	if err != nil {
		return prev, 0, err
	}
	if sink != nil {
		sink.Calls(metaOf(&x), w.calls, calls)
	}
	x.trim()
	return &fileState{Size: t.size, Off: off, Rows: mergeRows(prev.Rows, w.rows), X: &x}, off - prev.Off, nil
}

// subagentType reads the agent's type from the meta file the CLI writes beside
// a subagent's transcript.
func subagentType(transcriptPath string) string {
	b, err := os.ReadFile(strings.TrimSuffix(transcriptPath, ".jsonl") + ".meta.json")
	if err != nil {
		return ""
	}
	var m struct {
		AgentType string `json:"agentType"`
	}
	_ = json.Unmarshal(b, &m)
	return m.AgentType
}

// transcript is one file to scan and what it belongs to.
type transcript struct {
	path    string
	size    int64
	session string // the session id
	parent  string // set for a subagent's transcript: the session that ran it
	account string
}

// transcripts lists the files to scan: one per SESSION, not one per file on disk,
// plus the transcripts of the subagents that session ran.
//
// This is the difference between a number and a wrong number. Switching a
// session's account copies its whole transcript into the target account's
// projects folder (see the account-switch note in CLAUDE.md), so a conversation
// that has moved around lives under every account it has ever run on. Counting
// the files would then count that conversation once per account: on the machine
// this was found, ONE session existed in seven folders at 211M/121M/202M/175M/
// 121M/199M/77M -- about 1.1GB of the 1.5GB corpus, all of it the same
// conversation, and the reported spend was inflated to match.
//
// history.go's scanHistory already had this problem and already solved it the
// same way, with the same tie-break and for a related reason: the copies are
// successive prefixes of one another, so the most recently written one is both
// the account the session last ran on and the most complete record of it. The
// older copies are strictly contained in it and must be dropped, not added.
//
// A subagent writes its own transcript, in `<id>/subagents/` beside its
// session's, and none of its calls appear in the session's file. They are read
// from the folder of the copy that won, so they are de-duplicated with it.
func transcripts(roots []Root) []transcript {
	type pick struct {
		t   transcript
		mod time.Time
	}
	best := map[string]pick{}
	for _, r := range roots {
		dirs, err := os.ReadDir(r.Dir)
		if err != nil {
			continue
		}
		for _, d := range dirs {
			if !d.IsDir() {
				continue
			}
			dir := filepath.Join(r.Dir, d.Name())
			entries, err := os.ReadDir(dir)
			if err != nil {
				continue
			}
			for _, e := range entries {
				if e.IsDir() || filepath.Ext(e.Name()) != ".jsonl" {
					continue
				}
				info, err := e.Info()
				if err != nil {
					continue
				}
				// The file name IS the session id, which is what makes the
				// de-duplication exact rather than a guess about content.
				id := strings.TrimSuffix(e.Name(), ".jsonl")
				if cur, ok := best[id]; ok && !info.ModTime().After(cur.mod) {
					continue
				}
				best[id] = pick{t: transcript{path: filepath.Join(dir, e.Name()), size: info.Size(), session: id, account: r.Name}, mod: info.ModTime()}
			}
		}
	}
	out := make([]transcript, 0, len(best))
	for id, p := range best {
		out = append(out, p.t)
		sub := filepath.Join(filepath.Dir(p.t.path), id, "subagents")
		entries, err := os.ReadDir(sub)
		if err != nil {
			continue
		}
		for _, e := range entries {
			if e.IsDir() || filepath.Ext(e.Name()) != ".jsonl" {
				continue
			}
			info, err := e.Info()
			if err != nil {
				continue
			}
			out = append(out, transcript{
				path: filepath.Join(sub, e.Name()), size: info.Size(),
				session: strings.TrimSuffix(e.Name(), ".jsonl"), parent: id, account: p.t.account,
			})
		}
	}
	// A stable order, so a rescan is deterministic.
	sort.Slice(out, func(i, j int) bool { return out[i].path < out[j].path })
	return out
}

// mergeRows folds a scan's new buckets into a file's existing rows.
func mergeRows(rows []Row, add map[Key]Tokens) []Row {
	if len(add) == 0 {
		return rows
	}
	byKey := make(map[Key]Tokens, len(rows)+len(add))
	for _, r := range rows {
		byKey[r.Key] = r.Tokens
	}
	for k, t := range add {
		cur := byKey[k]
		cur.Add(t)
		byKey[k] = cur
	}
	out := make([]Row, 0, len(byKey))
	for k, t := range byKey {
		out = append(out, Row{Key: k, Tokens: t})
	}
	sort.Slice(out, func(i, j int) bool {
		if out[i].Day != out[j].Day {
			return out[i].Day < out[j].Day
		}
		return out[i].Model < out[j].Model
	})
	return out
}
