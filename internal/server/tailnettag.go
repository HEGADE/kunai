package server

import (
	"encoding/json"
	"net"
	"net/http"
	"strings"

	"github.com/hegade/kunai/internal/tailnode"
)

// Tagging kunai's own tailnet device (Settings > Network, off by default).
//
// An untagged device acts as the person who signed it in, so under Tailscale's
// default access rules it reaches every device that person has. For a kunai on
// a box somebody else could break into (a cloud machine), that is the wrong
// way round: a stolen node key would reach the owner's laptop. Joined as
// tag:kunai, the device belongs to the tailnet instead, reaches only what the
// policy grants the tag, and is reached only by who the policy says. The
// snippet below is that policy. The tailnet gate (tailnetgate.go) needs the
// owner's login for a tagged device, since it has no person of its own, so
// tagging cannot be turned on without one.

// tailnetPolicySnippet is the access policy for a tagged kunai, in the
// tailnet policy file's HuJSON grants syntax: the owner owns the tag, the
// owner's devices reach every kunai on 443 (the device's app) and kunai's own
// port, and one kunai reaches another only on kunai's port (discovery and the
// push relay). Verified against tailscale.com/kb/1337/policy-syntax and the
// grants syntax reference: src and dst take a login or a tag, ip takes
// "tcp:<port>".
func tailnetPolicySnippet(owner, port string) string {
	if owner == "" {
		owner = "you@example.com"
	}
	if port == "" {
		port = "8443"
	}
	q := func(s string) string { b, _ := json.Marshal(s); return string(b) }
	ports := `"tcp:443", "tcp:` + port + `"`
	if port == "443" {
		ports = `"tcp:443"`
	}
	var b strings.Builder
	b.WriteString("// kunai: devices tagged " + tailnode.Tag + " belong to the tailnet, not to a person.\n")
	b.WriteString("\"tagOwners\": {\n")
	b.WriteString("  " + q(tailnode.Tag) + ": [" + q(owner) + "],\n")
	b.WriteString("},\n")
	b.WriteString("\"grants\": [\n")
	b.WriteString("  // Your devices reach every kunai: the app on 443 and kunai's own port.\n")
	b.WriteString("  {\"src\": [" + q(owner) + "], \"dst\": [" + q(tailnode.Tag) + "], \"ip\": [" + ports + "]},\n")
	b.WriteString("  // One kunai reaches another only on kunai's port, for discovery and push.\n")
	b.WriteString("  {\"src\": [" + q(tailnode.Tag) + "], \"dst\": [" + q(tailnode.Tag) + "], \"ip\": [\"tcp:" + port + "\"]},\n")
	b.WriteString("],\n")
	return b.String()
}

// kunaiPort is the port kunai serves on, which peers probe each other on.
func (s *Server) kunaiPort() string {
	if _, p, err := net.SplitHostPort(s.cfg.Addr); err == nil && p != "" {
		return p
	}
	return "8443"
}

// handleSetTailnetTag turns tagging on or off. It takes effect the next time
// the device starts, and a device already signed in asks for a fresh sign-in
// so it registers with the new tags.
func (s *Server) handleSetTailnetTag(w http.ResponseWriter, r *http.Request) {
	if s.cfg.DataDir == "" {
		writeErr(w, http.StatusServiceUnavailable, "no data dir configured")
		return
	}
	var body struct {
		Tagged bool `json:"tagged"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<10)).Decode(&body); err != nil {
		writeErr(w, http.StatusBadRequest, "invalid body")
		return
	}
	if body.Tagged && s.access.Get().Owner == "" {
		writeErr(w, http.StatusBadRequest, "Set the owner's Tailscale login first: a tagged device has no person of its own, so kunai needs to be told whose devices to let in.")
		return
	}
	if err := tailnode.SetTagged(s.cfg.DataDir, body.Tagged); err != nil {
		writeErr(w, http.StatusInternalServerError, "could not save the setting: "+err.Error())
		return
	}
	s.forgetTailnetPolicy()
	// A device turned on from Settings restarts in place, keeping its identity;
	// the one kunai booted with is only replaced by a restart.
	s.nodes.mu.Lock()
	late := s.nodes.late != nil
	s.nodes.mu.Unlock()
	if late {
		s.nodeOff()
		if err := s.nodeOn(); err != nil {
			writeErr(w, http.StatusInternalServerError, err.Error())
			return
		}
	}
	writeJSON(w, http.StatusOK, s.tailnetAccessView(r))
}
