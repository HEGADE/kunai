package session

import "sort"

// ring is a bounded FIFO of AppEvents kept for reconnect replay. Events are
// appended with strictly increasing Seq; when capacity is exceeded the oldest
// are dropped. since() returns every buffered event with Seq greater than a
// caller-supplied high-water mark, the core of detached-reconnect resume.
//
// It grows as events arrive and is circular once full, and both are measured
// fixes rather than tidiness. An AppEvent is 744 bytes, so allocating all
// 8000 slots up front reserved 5.7 MB for every session the moment it opened,
// including the many that never get past a few dozen events. And evicting by
// shifting the whole slice moved those same 5.7 MB on EVERY add once a long
// session filled up (0.49 ms per event, measured), where overwriting the
// oldest slot costs nothing.
type ring struct {
	buf  []AppEvent
	head int // index of the oldest event
	n    int // events held
	cap  int
}

// ringFirstGrow is the first allocation: enough for a short session without
// regrowing, small enough that an idle one costs ~48 KB rather than megabytes.
const ringFirstGrow = 64

func newRing(capacity int) *ring {
	if capacity < 1 {
		capacity = 1
	}
	return &ring{cap: capacity}
}

// add appends ev, evicting the oldest event if at capacity.
func (r *ring) add(ev AppEvent) {
	if r.n == r.cap {
		// Full: the oldest slot becomes the newest. Overwriting it also lets
		// go of whatever the evicted event referenced.
		r.buf[r.head] = ev
		r.head = (r.head + 1) % len(r.buf)
		return
	}
	if r.n == len(r.buf) {
		r.grow()
	}
	r.buf[(r.head+r.n)%len(r.buf)] = ev
	r.n++
}

// grow doubles the backing array (capped at cap), unrolling it so the oldest
// event lands at index 0.
func (r *ring) grow() {
	size := len(r.buf) * 2
	if size < ringFirstGrow {
		size = ringFirstGrow
	}
	if size > r.cap {
		size = r.cap
	}
	next := make([]AppEvent, size)
	for i := 0; i < r.n; i++ {
		next[i] = r.at(i)
	}
	r.buf, r.head = next, 0
}

// at is the i-th oldest buffered event.
func (r *ring) at(i int) AppEvent {
	return r.buf[(r.head+i)%len(r.buf)]
}

// len is how many events are buffered.
func (r *ring) len() int { return r.n }

// since returns all buffered events with Seq > afterSeq, in order. The result
// is a fresh slice safe for the caller to use without holding a lock. Seq only
// increases, so the start is found by binary search rather than a scan.
func (r *ring) since(afterSeq uint64) []AppEvent {
	start := sort.Search(r.n, func(i int) bool { return r.at(i).Seq > afterSeq })
	out := make([]AppEvent, 0, r.n-start)
	for i := start; i < r.n; i++ {
		out = append(out, r.at(i))
	}
	return out
}

// oldestSeq is the lowest Seq still buffered (0 if empty). If a client's
// afterSeq is below this, some history was evicted and the gap is unrecoverable
// from the buffer alone.
func (r *ring) oldestSeq() uint64 {
	if r.n == 0 {
		return 0
	}
	return r.at(0).Seq
}
