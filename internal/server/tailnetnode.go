package server

import (
	"context"
	"net"
	"net/http"
	"strconv"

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

// handleTailnetNode reports the node, so the app can show the sign-in link, the
// address, and anything in the tailnet's settings that is stopping it.
func (s *Server) handleTailnetNode(w http.ResponseWriter, r *http.Request) {
	if s.node == nil {
		writeJSON(w, http.StatusOK, tailnode.Status{Enabled: false})
		return
	}
	writeJSON(w, http.StatusOK, s.node.Status())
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
