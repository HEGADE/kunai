package server

import (
	"encoding/json"
	"errors"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"

	"github.com/hegade/kunai/internal/tailnode"
)

// tailnetAccessFile is <dataDir>/tailnet-access.json: who besides the owner may
// drive this machine over the tailnet, and who the owner is when the node
// cannot say (a tagged node has no person). A missing file is the default and
// means "the owner only".
const tailnetAccessFile = "tailnet-access.json"

type tailnetAccessConfig struct {
	// Owner is the owner's Tailscale login, for a machine whose node is tagged
	// and so has no person of its own. Optional on an untagged node, where the
	// node's own person is always an owner as well.
	Owner string `json:"owner,omitempty"`
	// Allowed are more people, by login, who may use this machine fully.
	Allowed []string `json:"allowed,omitempty"`
	// LastOwners is the last person each of this machine's tailnet nodes
	// ("host", "node") was signed in as while untagged, written by kunai
	// itself. It is the fallback for a node that has since been tagged, and
	// what Settings prefills the owner with. Kept per node because the host and
	// kunai's own device can be on different tailnets as different people.
	LastOwners map[string]string `json:"last_owners,omitempty"`
}

// lastOwner is the person last seen owning the named node, else any node.
func (c tailnetAccessConfig) lastOwner(name string) string {
	if l := c.LastOwners[name]; l != "" {
		return l
	}
	for _, k := range []string{"node", "host"} {
		if l := c.LastOwners[k]; l != "" {
			return l
		}
	}
	return ""
}

type tailnetAccess struct {
	path string
	mu   sync.Mutex
	cfg  tailnetAccessConfig
}

func loadTailnetAccess(dataDir string) *tailnetAccess {
	a := &tailnetAccess{}
	if dataDir == "" {
		return a
	}
	a.path = filepath.Join(dataDir, tailnetAccessFile)
	if b, err := os.ReadFile(a.path); err == nil {
		// A malformed file is read as empty rather than fatal: the owner rule
		// does not depend on it, so the worst case is the default.
		_ = json.Unmarshal(b, &a.cfg)
	}
	return a
}

func (a *tailnetAccess) Get() tailnetAccessConfig {
	if a == nil {
		return tailnetAccessConfig{}
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	c := a.cfg
	c.Allowed = append([]string(nil), a.cfg.Allowed...)
	c.LastOwners = make(map[string]string, len(a.cfg.LastOwners))
	for k, v := range a.cfg.LastOwners {
		c.LastOwners[k] = v
	}
	return c
}

// SawOwner records the person an untagged node was signed in as, only when it
// changed, so a steady state never writes.
func (a *tailnetAccess) SawOwner(node, login string) {
	if a == nil {
		return
	}
	login = strings.ToLower(strings.TrimSpace(login))
	a.mu.Lock()
	defer a.mu.Unlock()
	if login == "" || a.cfg.LastOwners[node] == login {
		return
	}
	if a.cfg.LastOwners == nil {
		a.cfg.LastOwners = map[string]string{}
	}
	a.cfg.LastOwners[node] = login
	_ = a.saveLocked()
}

// Set saves what Settings edits. LastOwners is kunai's own record and is kept.
func (a *tailnetAccess) Set(c tailnetAccessConfig) error {
	if a == nil {
		return errors.New("no data dir configured")
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	c.LastOwners = a.cfg.LastOwners
	a.cfg = c
	return a.saveLocked()
}

func (a *tailnetAccess) saveLocked() error {
	if a.path == "" {
		return nil
	}
	b, _ := json.MarshalIndent(a.cfg, "", "  ")
	tmp := a.path + ".tmp"
	if err := os.WriteFile(tmp, append(b, '\n'), 0o600); err != nil {
		return err
	}
	return os.Rename(tmp, a.path)
}

// validLogin is a loose check on a Tailscale login: an email, or a GitHub-style
// name@github. Anything with whitespace or no @ is a typo, not a person.
func validLogin(l string) bool {
	return l != "" && strings.Contains(l, "@") && !strings.ContainsAny(l, " \t\r\n,")
}

// tailnetAccessView is what Settings shows: the saved list plus who the gates
// actually let in right now.
type tailnetAccessView struct {
	Owner     string   `json:"owner"`
	Allowed   []string `json:"allowed"`
	LastOwner string   `json:"last_owner,omitempty"`
	// Owners is who the gates treat as the owner at this moment, and AnyUser
	// says the owner is unknown and every person's device is let in.
	Owners  []string `json:"owners"`
	AnyUser bool     `json:"any_user"`
	// You is the person this request came from over the tailnet, empty from
	// this machine itself.
	You string `json:"you,omitempty"`
	// Tagging kunai's own device (tailnettag.go): whether it is asked for,
	// the tag, whether the running device carries it, and the policy to paste
	// into the tailnet's access controls first.
	TagDevice bool   `json:"tag_device"`
	Tag       string `json:"tag"`
	TagActive bool   `json:"tag_active"`
	Snippet   string `json:"snippet"`
}

func (s *Server) tailnetAccessView(r *http.Request) tailnetAccessView {
	c := s.access.Get()
	v := tailnetAccessView{Owner: c.Owner, Allowed: c.Allowed, LastOwner: c.lastOwner("node")}
	if v.Allowed == nil {
		v.Allowed = []string{}
	}
	var pol tailnetPolicy
	if g := gateOf(r); g != nil {
		pol = g.currentPolicy(r.Context())
	} else if g := s.anyTailnetGate(); g != nil {
		pol = g.currentPolicy(r.Context())
	}
	v.Owners, v.AnyUser = pol.Owners, pol.AnyUser
	if v.Owners == nil {
		v.Owners = []string{}
	}
	if who := tailnetWhoOf(r); who != nil {
		v.You = who.Login
	}
	v.Tag = tailnode.Tag
	if s.cfg.DataDir != "" {
		v.TagDevice = tailnode.WantTagged(s.cfg.DataDir)
	}
	for _, t := range s.tailnetStatus().Tags {
		if t == tailnode.Tag {
			v.TagActive = true
		}
	}
	owner := c.Owner
	if owner == "" && len(v.Owners) > 0 {
		owner = v.Owners[0]
	}
	if owner == "" {
		owner = v.LastOwner
	}
	v.Snippet = tailnetPolicySnippet(owner, s.kunaiPort())
	return v
}

func (s *Server) handleTailnetAccess(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, s.tailnetAccessView(r))
}

func (s *Server) handleSetTailnetAccess(w http.ResponseWriter, r *http.Request) {
	var body struct {
		Owner   string   `json:"owner"`
		Allowed []string `json:"allowed"`
	}
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<14)).Decode(&body); err != nil {
		writeErr(w, http.StatusBadRequest, "invalid body")
		return
	}
	c := s.access.Get()
	c.Owner = strings.ToLower(strings.TrimSpace(body.Owner))
	if c.Owner != "" && !validLogin(c.Owner) {
		writeErr(w, http.StatusBadRequest, "The owner should be a Tailscale login, like you@example.com.")
		return
	}
	c.Allowed = nil
	seen := map[string]bool{}
	for _, l := range normLogins(body.Allowed) {
		if !validLogin(l) {
			writeErr(w, http.StatusBadRequest, l+" is not a Tailscale login (it should look like name@example.com).")
			return
		}
		if !seen[l] {
			seen[l] = true
			c.Allowed = append(c.Allowed, l)
		}
	}
	if c.Owner == "" && s.cfg.DataDir != "" && tailnode.WantTagged(s.cfg.DataDir) {
		writeErr(w, http.StatusBadRequest, "kunai's device is tagged, so it needs the owner's login: a tagged device has no person of its own. Turn the tag off first to clear it.")
		return
	}
	// Never let a change lock out the device making it. From the machine itself
	// there is nothing to lose (loopback is always open), so only a tailnet
	// request is checked, against the policy this change would produce.
	if who := tailnetWhoOf(r); who != nil && !who.Self && len(who.Tags) == 0 {
		if g := gateOf(r); g != nil {
			if decideTailnet(who, nil, r.Method, r.URL.Path, g.policyWith(r.Context(), c)) != "" {
				writeErr(w, http.StatusBadRequest, "That would lock out the device you are using ("+who.Login+"). Add yourself, or make this change from the machine itself.")
				return
			}
		}
	}
	if err := s.access.Set(c); err != nil {
		writeErr(w, http.StatusInternalServerError, "could not save: "+err.Error())
		return
	}
	s.forgetTailnetPolicy()
	writeJSON(w, http.StatusOK, s.tailnetAccessView(r))
}

func appendUnique(list []string, v string) []string {
	for _, x := range list {
		if x == v {
			return list
		}
	}
	return append(append([]string(nil), list...), v)
}
