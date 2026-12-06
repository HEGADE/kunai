package session

import "sync"

// IDLocks is one mutex per session id, made on demand and dropped once nobody
// holds or waits on it, so a long-lived server does not keep a lock for every
// session it ever had.
//
// It exists because a respawn of one session is several steps (read the live
// session, copy its transcript, close it, create the new one) and two respawns
// of the SAME session interleaving those steps was a real failure: two account
// switches staged one transcript through one temp file and each deleted the
// other's, so both failed and the session stayed where it was, or one won with a
// copy taken from the account the session had already left. Respawns of
// different sessions never contend.
type IDLocks struct {
	mu sync.Mutex
	m  map[string]*idLock
}

type idLock struct {
	mu   sync.Mutex
	refs int
}

// Lock takes id's lock and returns the function that releases it.
func (l *IDLocks) Lock(id string) (unlock func()) {
	l.mu.Lock()
	if l.m == nil {
		l.m = map[string]*idLock{}
	}
	e := l.m[id]
	if e == nil {
		e = &idLock{}
		l.m[id] = e
	}
	e.refs++
	l.mu.Unlock()

	e.mu.Lock()
	return func() {
		e.mu.Unlock()
		l.mu.Lock()
		e.refs--
		if e.refs == 0 {
			delete(l.m, id)
		}
		l.mu.Unlock()
	}
}
