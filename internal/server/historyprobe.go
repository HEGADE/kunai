package server

import (
	"sync"
	"time"
)

// probeMemo remembers what probeTranscript read from each transcript, keyed by
// the file's size and mtime, so the Recent list does not re-read every
// transcript on every poll.
//
// Every client polls /api/history (the desktop app every 20 seconds, the web
// app on its own beat), and a scan opened each transcript, decoded up to sixty
// lines from its head and read a 128KB tail, for answers that only change
// when the file does. Measured on a real corpus of ~300 transcripts over
// eleven accounts: 50ms and ~37MB allocated a request, nearly all of it this;
// 3.8ms and under 1MB with it remembered. A transcript is append-only, so a size or a
// time that has not moved means the same bytes and the same answer; a file
// that changed in any way is simply read again.
type probeMemo struct {
	mu sync.Mutex
	m  map[string]probeEntry
}

type probeEntry struct {
	size  int64
	mtime time.Time
	probe transcriptProbe
	used  time.Time
}

// probeForget drops an entry nobody has asked about for this long, so a
// transcript that was deleted or moved does not stay in memory for ever.
const probeForget = 10 * time.Minute

var transcriptProbes = &probeMemo{m: map[string]probeEntry{}}

// get returns the probe of the transcript at path, reading it only if it is
// new or has changed since it was last read.
func (pm *probeMemo) get(path string, size int64, mtime time.Time) transcriptProbe {
	now := time.Now()
	pm.mu.Lock()
	e, ok := pm.m[path]
	if ok && e.size == size && e.mtime.Equal(mtime) {
		e.used = now
		pm.m[path] = e
		pm.mu.Unlock()
		return e.probe
	}
	pm.mu.Unlock()
	// Read outside the lock: a slow disk must not hold up another scan.
	p := probeTranscript(path)
	pm.mu.Lock()
	pm.m[path] = probeEntry{size: size, mtime: mtime, probe: p, used: now}
	for k, v := range pm.m {
		if now.Sub(v.used) > probeForget {
			delete(pm.m, k)
		}
	}
	pm.mu.Unlock()
	return p
}
