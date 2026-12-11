// Package usagestats answers "what did all of this cost" from the transcripts
// that are already on disk.
//
// The whole feature rests on one fact: every assistant message the CLI writes to
// `<configDir>/projects/*/<id>.jsonl` carries its own `usage` block and the model
// that produced it. So the answer is computable RETROACTIVELY, over history that
// predates this code, with nothing needing to have been recorded in advance. That
// is why this reads transcripts rather than instrumenting the live session: a
// meter that only counts from the day you install it is not the number anyone
// wants to see.
//
// The corpus is the constraint. On the machine this was written for it is ~1.5GB
// across ~145 files spread over seven accounts, so parsing it per request is out
// of the question -- `history.go` already learned that lesson at 69MB. Two things
// make it cheap. A transcript is APPEND-ONLY, so a rescan seeks to where the last
// one stopped and reads only what has arrived since; and the result is aggregated
// into (day, model) buckets as it goes, so what is kept is a few hundred rows per
// file rather than anything proportional to its size.
package usagestats

import (
	"time"
)

// Key is one bucket of spend: a day, and the model that spent it.
//
// Day is a local calendar date (YYYY-MM-DD) rather than UTC, because the question
// is "what did I spend today" and today is a thing that happens where the person
// is standing.
type Key struct {
	Day   string `json:"day"`
	Model string `json:"model"`
}

// Tokens is what one bucket used.
//
// The two cache-write fields are kept apart because they are priced apart: a
// 5-minute write is 1.25x the input rate and a 1-hour write is 2x. Summing them
// into one number, which the transcript's own `cache_creation_input_tokens` does,
// would quietly under-bill every long-lived cache.
type Tokens struct {
	Input        int64 `json:"in"`
	CacheWrite5m int64 `json:"w5"`
	CacheWrite1h int64 `json:"w1"`
	CacheRead    int64 `json:"r"`
	Output       int64 `json:"out"`
	Responses    int64 `json:"n"`
	// Carried is the part of CacheRead that was re-reading earlier tool
	// results (see walk.go). It is inside CacheRead, not beside it, so it is
	// not part of Total.
	Carried int64 `json:"cr,omitempty"`
	// MissW5 and MissW1 are the cache writes that re-wrote a context the cache
	// had lost, and Excess the context re-read past longCtx: the dated half of
	// X-ray's findings, so a window can count only its own days.
	MissW5 int64 `json:"m5,omitempty"`
	MissW1 int64 `json:"m1,omitempty"`
	Excess int64 `json:"ex,omitempty"`
}

// Add folds one bucket into another.
func (t *Tokens) Add(o Tokens) {
	t.Input += o.Input
	t.CacheWrite5m += o.CacheWrite5m
	t.CacheWrite1h += o.CacheWrite1h
	t.CacheRead += o.CacheRead
	t.Output += o.Output
	t.Responses += o.Responses
	t.Carried += o.Carried
	t.MissW5 += o.MissW5
	t.MissW1 += o.MissW1
	t.Excess += o.Excess
}

// Total is every token the bucket touched, cached or not. This is the "processed
// tokens" headline, and it is deliberately enormous: a long turn re-reads its
// whole context on every tool call, so cache reads dominate by an order of
// magnitude. That is the honest number, and it is exactly why the split matters.
func (t Tokens) Total() int64 {
	return t.Input + t.CacheWrite5m + t.CacheWrite1h + t.CacheRead + t.Output
}

// Row is a bucket in the form it persists as. A map cannot be a JSON key here
// (Key is a struct), and a flat row is also what the aggregator wants.
type Row struct {
	Key
	Tokens
}

// ScanFile reads a transcript from a byte offset and returns the spend it found
// plus the offset to resume from next time. It is the usage half of the walker
// (walk.go), kept as its own entry point for callers that want only that.
//
// The returned offset is always the end of the last COMPLETE record. A transcript
// being appended to while this runs will usually end mid-line, and stopping short
// of that partial line is what makes the resume exact rather than approximately
// right: the next scan re-reads those bytes once they are whole.
func ScanFile(path string, from int64) (map[Key]Tokens, int64, error) {
	w := newWalker(&XState{}, &Table{})
	off, err := walkFile(path, from, w)
	if err != nil {
		return nil, from, err
	}
	return w.rows, off, nil
}

// localDay turns a transcript timestamp into the calendar day it happened on,
// here.
func localDay(ts string) (string, bool) {
	t, err := time.Parse(time.RFC3339, ts)
	if err != nil {
		return "", false
	}
	return t.Local().Format("2006-01-02"), true
}
