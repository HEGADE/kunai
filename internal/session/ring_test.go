package session

import "testing"

func TestRingSinceReturnsEventsAfterSeq(t *testing.T) {
	r := newRing(10)
	for i := uint64(1); i <= 5; i++ {
		r.add(AppEvent{Seq: i, T: EvDelta})
	}
	got := r.since(2)
	if len(got) != 3 {
		t.Fatalf("since(2): want 3 events, got %d", len(got))
	}
	if got[0].Seq != 3 || got[2].Seq != 5 {
		t.Fatalf("since(2): want seqs 3..5, got %d..%d", got[0].Seq, got[2].Seq)
	}
	if n := len(r.since(5)); n != 0 {
		t.Fatalf("since(5): want 0, got %d", n)
	}
	if n := len(r.since(0)); n != 5 {
		t.Fatalf("since(0): want all 5, got %d", n)
	}
}

func TestRingEvictsOldestAtCapacity(t *testing.T) {
	r := newRing(3)
	for i := uint64(1); i <= 5; i++ {
		r.add(AppEvent{Seq: i})
	}
	if r.len() != 3 {
		t.Fatalf("want len 3, got %d", r.len())
	}
	if r.oldestSeq() != 3 {
		t.Fatalf("want oldestSeq 3 after eviction, got %d", r.oldestSeq())
	}
	got := r.since(0)
	if got[0].Seq != 3 || got[2].Seq != 5 {
		t.Fatalf("want retained seqs 3..5, got %d..%d", got[0].Seq, got[2].Seq)
	}
}

// An idle session must not pay for a full history it never writes: the ring
// used to allocate every slot on open, 5.7 MB per session at 8000 slots.
func TestRingAllocatesOnlyWhatItHolds(t *testing.T) {
	r := newRing(ringCapacity)
	if cap(r.buf) != 0 {
		t.Fatalf("a new ring reserved %d slots before holding anything", cap(r.buf))
	}
	for i := uint64(1); i <= 10; i++ {
		r.add(AppEvent{Seq: i})
	}
	if cap(r.buf) > ringFirstGrow {
		t.Errorf("10 events reserved %d slots, want at most %d", cap(r.buf), ringFirstGrow)
	}
	for i := uint64(11); i <= uint64(ringCapacity)*3; i++ {
		r.add(AppEvent{Seq: i})
	}
	if cap(r.buf) != ringCapacity {
		t.Errorf("full ring holds %d slots, want exactly the capacity %d", cap(r.buf), ringCapacity)
	}
}

// Once full the ring overwrites in place, so order has to survive the oldest
// slot wandering around the array: every since() must still come back in Seq
// order, from the right starting point, whatever the head's position.
func TestRingKeepsOrderAcrossWrapAround(t *testing.T) {
	const capacity = 100
	r := newRing(capacity)
	for last := uint64(1); last <= 1000; last++ {
		r.add(AppEvent{Seq: last})
		oldest := uint64(1)
		if last > capacity {
			oldest = last - capacity + 1
		}
		if r.oldestSeq() != oldest {
			t.Fatalf("after %d: oldestSeq %d, want %d", last, r.oldestSeq(), oldest)
		}
		after := oldest + (last-oldest)/2
		got := r.since(after)
		if uint64(len(got)) != last-after {
			t.Fatalf("after %d: since(%d) gave %d events, want %d", last, after, len(got), last-after)
		}
		for i, ev := range got {
			if ev.Seq != after+1+uint64(i) {
				t.Fatalf("after %d: since(%d)[%d] = %d, out of order", last, after, i, ev.Seq)
			}
		}
		if all := r.since(0); uint64(len(all)) != last-oldest+1 || all[0].Seq != oldest {
			t.Fatalf("after %d: since(0) = %d events from %d", last, len(all), all[0].Seq)
		}
	}
}

func BenchmarkRingAddWhenFull(b *testing.B) {
	r := newRing(ringCapacity)
	for i := 0; i < ringCapacity; i++ {
		r.add(AppEvent{Seq: uint64(i + 1)})
	}
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		r.add(AppEvent{Seq: uint64(ringCapacity + i + 1)})
	}
}
