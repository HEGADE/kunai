package server

import (
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"
)

// A server that runs from inside the Mac app (kunai.app/Contents/MacOS/
// kunai-server) must never update itself. Self-update swaps the binary file in
// place, and inside a signed app that breaks the app's signature: the next
// launch of the app is refused, or the service manager is refused the server,
// and either way the machine goes dark until somebody reinstalls by hand. So
// the APP is the updater for its own server, and the server only reports that
// a newer version exists (the client compares versions, as it always has) and
// refuses the swap with a sentence saying who does it instead.
//
// Decided from where the binary lives rather than from a flag alone, because a
// flag can be left off a service file and the file system cannot lie about
// this: a binary inside an .app bundle is the app's, whoever started it.
// -no-self-update says the same for any other install that wants it.

// appUpdateRefusal is what the Update button gets back from a server the app
// owns.
const appUpdateRefusal = "this kunai runs inside the kunai app, which updates it: install the newer app instead"

// insideAppBundle reports whether exe is a program inside a macOS app bundle.
func insideAppBundle(exe string) bool {
	return strings.Contains(filepath.ToSlash(exe), ".app/Contents/")
}

// ownBinary is this process's executable with symlinks resolved, or "".
func ownBinary() string {
	self, err := os.Executable()
	if err != nil {
		return ""
	}
	if resolved, err := filepath.EvalSymlinks(self); err == nil {
		return resolved
	}
	return self
}

// inBundle is insideAppBundle(ownBinary()), worked out once: /api/stats asks
// on every poll and the answer cannot change while the process runs.
var inBundle = sync.OnceValue(func() bool { return insideAppBundle(ownBinary()) })

// updatedByApp reports whether something other than this server updates it.
func (s *Server) updatedByApp() bool {
	return s.cfg.NoSelfUpdate || inBundle()
}

// refuseAppUpdate answers an update request on a server the app owns. True
// when it answered.
func (s *Server) refuseAppUpdate(w http.ResponseWriter) bool {
	if !s.updatedByApp() {
		return false
	}
	writeErr(w, http.StatusConflict, appUpdateRefusal)
	return true
}
