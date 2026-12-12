package server

import (
	"context"
	"encoding/json"
	"net"
	"net/http"
	"strconv"
	"sync"

	"github.com/hegade/kunai/internal/session"
	"github.com/hegade/kunai/internal/tailnode"
)

// kunai as its own device on the tailnet (-tsnet). The node itself lives in
// internal/tailnode; this file is what the server does differently because of it.
//
// What changes, and why each one has to:
//
//   - The app is served on the node at 443 (tailnetHandler), with the tailnet's
//     perimeter rather than the main listener's, because the main listener of a
//     node install is usually loopback and its guard refuses tailnet names.
//   - Previews forward through the node (newNodePreviewForwarder). The node's
//     address exists only inside kunai's userspace network stack, so a port
//     opened with net.Listen is on an address the phone cannot reach, and a dev
//     server bound to 0.0.0.0 is reachable on every address EXCEPT the node's.
//   - Public share links are not offered yet (nodeFunnelRefusal). The Funnel
//     kunai drives today is the machine's own, through the tailscale CLI, under
//     the machine's name; a link built from the node's name would point at a
//     device that is not funnelling anything. The node can funnel by itself
//     (tsnet.ListenFunnel), which also ends the "mapping outlives the process"
//     class of bug, and that is the next step rather than this one.

// SetTailnetNode makes kunai serve on its own tailnet device. Called before Run.
func (s *Server) SetTailnetNode(n *tailnode.Node) { s.node = n }

// Turning the node on and off from Settings.
//
// It used to be a startup flag only, so the panel that showed it told you to go
// and edit a service file: a setting that sends you to a terminal is not a
// setting. Now the switch is in the data dir (tailnode.Wanted) and acts at once.
//
// Turning ON starts a node right away, with no restart, and the app answers on
// it as soon as it is signed in. That node is held apart from s.node (lateNode)
// on purpose: s.node is the one kunai BOOTED with, and previews, the funnel
// refusal and this machine's public URL were all set up around it at start.
// Swapping it under them would leave preview links naming the node while the
// forwards were opened on the host. So a node turned on at runtime serves the
// app and nothing else until the next start adopts it -- which the card says,
// with a restart button beside it.
//
// Turning OFF stops whichever node is running and keeps its identity on disk,
// so turning it back on needs no second sign-in. A node kunai booted with is
// still the address everything else names, so after turning that one off the
// card asks for a restart to finish.

// nodeState is the runtime half: a node started after boot, and whether the
// one booted with has been switched off.
type nodeState struct {
	mu      sync.Mutex
	late    lateNode
	bootOff bool
}

// newLateNode is how a runtime node is made, a variable so a test can turn
// the switch on without a real node joining a real tailnet.
var newLateNode = func(dir, host string) lateNode { return tailnode.New(dir, host) }

// lateNode is the slice of a node the switch needs.
type lateNode interface {
	Start(ctx context.Context) error
	Adopt(url string)
	Serve(ctx context.Context, h http.Handler)
	Status() tailnode.Status
	Close() error
	SetTags(tags []string)
	// The node is also what says who a connection to it came from, for the
	// tailnet gate.
	tailnetSource
}

func (s *Server) tailnetStatus() tailnode.Status {
	s.nodes.mu.Lock()
	late, bootOff := s.nodes.late, s.nodes.bootOff
	s.nodes.mu.Unlock()
	var st tailnode.Status
	switch {
	case late != nil:
		st = late.Status()
	case s.node != nil && !bootOff:
		st = s.node.Status()
	case bootOff:
		st = tailnode.Status{Enabled: false, RestartNeeded: true}
	default:
		st = tailnode.Status{Enabled: false}
	}
	if st.RestartNeeded {
		st.RunningSessions = s.runningSessions()
	}
	return st
}

// runningSessions counts what a restart would interrupt.
func (s *Server) runningSessions() int {
	if s.mgr == nil {
		return 0
	}
	n := 0
	for _, m := range s.mgr.List() {
		if m.State == session.StateRunning || m.State == session.StateAwaiting {
			n++
		}
	}
	return n
}

// handleTailnetNode reports the node, so the app can show the switch, the
// sign-in link, the address, and anything in the tailnet's settings that is
// stopping it.
func (s *Server) handleTailnetNode(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, s.tailnetStatus())
}

// handleSetTailnetNode is the switch. Body: {"enabled": true}.
func (s *Server) handleSetTailnetNode(w http.ResponseWriter, r *http.Request) {
	if s.cfg.DataDir == "" {
		writeErr(w, http.StatusServiceUnavailable, "no data dir configured")
		return
	}
	var body struct {
		Enabled bool `json:"enabled"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<10)).Decode(&body); err != nil {
		writeErr(w, http.StatusBadRequest, "invalid body")
		return
	}
	if err := tailnode.SetWanted(s.cfg.DataDir, body.Enabled); err != nil {
		writeErr(w, http.StatusInternalServerError, "could not save the setting: "+err.Error())
		return
	}
	if body.Enabled {
		if err := s.nodeOn(); err != nil {
			writeErr(w, http.StatusInternalServerError, err.Error())
			return
		}
	} else {
		s.nodeOff()
	}
	writeJSON(w, http.StatusOK, s.tailnetStatus())
}

func (s *Server) nodeOn() error {
	s.nodes.mu.Lock()
	defer s.nodes.mu.Unlock()
	if s.nodes.late != nil || (s.node != nil && !s.nodes.bootOff) {
		return nil // already on
	}
	host := s.cfg.TSNetHostname
	if host == "" {
		host = tailnode.DefaultHostname(buildChannel)
	}
	ctx := s.baseCtx
	if ctx == nil {
		ctx = context.Background()
	}
	n := newLateNode(tailnode.Dir(s.cfg.DataDir), host)
	if tailnode.WantTagged(s.cfg.DataDir) {
		n.SetTags([]string{tailnode.Tag})
	}
	if err := n.Start(ctx); err != nil {
		return err
	}
	n.Adopt(s.cfg.PublicURL)
	go n.Serve(ctx, s.tailnetHandler(func() tailnetSource { return n }))
	s.nodes.late = n
	return nil
}

func (s *Server) nodeOff() {
	s.nodes.mu.Lock()
	defer s.nodes.mu.Unlock()
	if s.nodes.late != nil {
		_ = s.nodes.late.Close()
		s.nodes.late = nil
	}
	if s.node != nil && !s.nodes.bootOff {
		_ = s.node.Close()
		s.nodes.bootOff = true
	}
}

// nodeFunnelRefusal is why public share links are unavailable on a node install.
const nodeFunnelRefusal = "Public links aren't available yet while kunai runs as its own tailnet device. Shares still work for anyone on your tailnet."

// newNodePreviewForwarder forwards previews on the node rather than on a host
// address. The splice is unchanged; only where the listener is opened differs.
func newNodePreviewForwarder(ctx context.Context, n *tailnode.Node) *previewForwarder {
	p := newPreviewForwarder(ctx, n.Status().Hostname)
	p.listen = func(port int) (net.Listener, error) { return n.Listen(":" + strconv.Itoa(port)) }
	return p
}
