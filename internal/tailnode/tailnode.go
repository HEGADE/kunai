// Package tailnode runs kunai as a device of its own on your tailnet.
//
// The ordinary install borrows the machine's Tailscale: it binds the tailnet
// address the Tailscale app gave this computer and asks the `tailscale` CLI for a
// certificate. That ties kunai to the app being installed, running, signed into
// the right tailnet and allowed by whoever administers the machine -- which on a
// work laptop is exactly the part you do not control.
//
// A node removes the borrowing. kunai embeds Tailscale (tailscale.com/tsnet),
// joins the tailnet as its own device with its own name, address and
// certificate, and serves the app there on 443. The machine's Tailscale app can
// be off, signed into a company tailnet, or absent; this device is unaffected.
// It still needs YOUR tailnet: it appears in your device list, owned by whoever
// signed it in, beside the machine's own entry.
//
// Three properties of tsnet shape this file, all read from its source rather
// than assumed:
//
//   - ListenTLS blocks until the node is logged in (it calls Up with a background
//     context), so serving is started off the boot path or a machine that has
//     never been signed in would never finish starting.
//   - ListenTLS refuses outright unless the tailnet has MagicDNS and HTTPS
//     certificates turned on. That is a setting in somebody's admin panel, so it
//     is reported where they will see it and retried, not just logged.
//   - The login URL is only ever logged by tsnet, every five seconds. The node
//     reads it from status instead, so the app can show it as a link and the log
//     says it once.
package tailnode

import (
	"context"
	"errors"
	"fmt"
	"log"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"tailscale.com/ipn/ipnstate"
	"tailscale.com/tsnet"
)

// State is where the node is in joining the tailnet, as the app shows it.
type State string

const (
	Starting   State = "starting"    // the node is coming up
	NeedsLogin State = "needs_login" // waiting for somebody to open AuthURL
	Running    State = "running"     // joined; Serving says whether the app is up on it
	Failed     State = "error"       // cannot join or cannot serve; Error says why
)

// Status is a snapshot of the node for the API.
type Status struct {
	Enabled  bool   `json:"enabled"`
	Hostname string `json:"hostname"`
	State    State  `json:"state"`
	// AuthURL is the link that signs this node in. Present only while it needs
	// one: whoever opens it decides which tailnet the node joins.
	AuthURL string `json:"auth_url,omitempty"`
	// URL is where the app answers on the node, once it has a name.
	URL string `json:"url,omitempty"`
	// Serving is true once the app is actually listening on the node.
	Serving bool `json:"serving"`
	// Adopted reports whether URL is this machine's address in kunai (push,
	// previews, the handoff link). It is not, until a restart, when the node was
	// signed in after kunai had already started.
	Adopted bool `json:"adopted"`
	// KeyExpiry is when the node's login lapses, if the tailnet expires keys.
	// After it the link stops working with no other symptom, so it is shown.
	KeyExpiry *time.Time `json:"key_expiry,omitempty"`
	Error     string     `json:"error,omitempty"`
}

// Node is kunai's own device on the tailnet.
type Node struct {
	ts       *tsnet.Server
	dir      string
	hostname string

	mu       sync.Mutex
	state    State
	authURL  string
	url      string
	serving  bool
	adopted  string // the URL kunai was started with as its address, if any
	expiry   *time.Time
	err      string
	saidAuth string // the login URL last written to the log, so it is said once
}

// urlFile remembers the node's address between runs, so a restart can adopt it
// as this machine's public URL without waiting on the network.
const urlFile = "kunai-url"

// New prepares a node that keeps its identity under dir. It does not touch the
// network until Start.
func New(dir, hostname string) *Node {
	n := &Node{dir: dir, hostname: hostname, state: Starting}
	n.ts = &tsnet.Server{
		Dir:      dir,
		Hostname: hostname,
		// tsnet repeats the login URL every five seconds through UserLogf. The
		// node says it once, from status, so that line is dropped here and
		// everything else is kept.
		UserLogf: func(format string, args ...any) {
			msg := fmt.Sprintf(format, args...)
			if strings.Contains(msg, "To start this tsnet server") {
				return
			}
			log.Printf("tailnet node: %s", msg)
		},
		// Logf (the backend's own debug stream) is left nil: tsnet discards it,
		// and it is thousands of lines a day nobody reads.
	}
	return n
}

// Start brings the node up and begins tracking its state. It returns at once;
// signing in and serving happen in the background.
func (n *Node) Start(ctx context.Context) error {
	// The directory holds this device's private keys, so nobody else reads it.
	if err := os.MkdirAll(n.dir, 0o700); err != nil {
		return fmt.Errorf("tailnet node: %w", err)
	}
	if err := n.ts.Start(); err != nil {
		return fmt.Errorf("tailnet node: %w", err)
	}
	go n.watch(ctx)
	return nil
}

// KnownURL is the address the node had last time it ran, if it ever got one.
// Written only once the node was actually running, which is what makes it the
// signal for "signed in before". tailscaled.state is not: tsnet writes it the
// moment it starts, so it exists for a node that has never joined anything.
func (n *Node) KnownURL() string {
	b, err := os.ReadFile(filepath.Join(n.dir, urlFile))
	if err != nil {
		return ""
	}
	return strings.TrimSpace(string(b))
}

// Adopt records which address kunai started with, so the status can say whether
// the node's address is the one push and previews are using.
func (n *Node) Adopt(url string) {
	n.mu.Lock()
	n.adopted = url
	n.mu.Unlock()
}

// Listen opens a TCP listener on the node, at addr such as ":3000". Previews use
// it: a port forwarded for the phone has to be on the address the phone has.
func (n *Node) Listen(addr string) (net.Listener, error) {
	return n.ts.Listen("tcp", addr)
}

// Serve puts h on the node at 443 with the tailnet's certificate, retrying
// until it works or ctx ends. It blocks, so callers run it in a goroutine.
func (n *Node) Serve(ctx context.Context, h http.Handler) {
	for ctx.Err() == nil {
		ln, err := n.ts.ListenTLS("tcp", ":443")
		if err != nil {
			// The usual reason is a tailnet setting (MagicDNS or HTTPS off), which
			// somebody can fix in their admin panel without restarting kunai, so
			// keep trying rather than give up on the first refusal.
			n.fail("cannot serve on the node: " + err.Error())
			select {
			case <-ctx.Done():
				return
			case <-time.After(30 * time.Second):
			}
			continue
		}
		srv := &http.Server{Handler: h, ReadHeaderTimeout: 10 * time.Second}
		go func() {
			<-ctx.Done()
			sctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
			defer cancel()
			_ = srv.Shutdown(sctx)
		}()
		// ListenTLS returns the moment the node runs, which can be before the
		// status poll has seen it, so the address is taken from the certificate
		// names rather than left blank in the one line that announces it. Only
		// for the log: n.url is observe's to set, because observe is what writes
		// it down for the next start, and it does that only when n.url changes.
		u := ""
		if d := n.ts.CertDomains(); len(d) > 0 {
			u = "https://" + d[0]
		}
		n.mu.Lock()
		n.serving, n.err = true, ""
		n.mu.Unlock()
		log.Printf("tailnet node: serving the app at %s", u)
		err = srv.Serve(ln)
		n.mu.Lock()
		n.serving = false
		n.mu.Unlock()
		if ctx.Err() != nil || errors.Is(err, http.ErrServerClosed) {
			return
		}
		n.fail("the app stopped serving on the node: " + err.Error())
		time.Sleep(5 * time.Second)
	}
}

// Status reports the node for the API.
func (n *Node) Status() Status {
	n.mu.Lock()
	defer n.mu.Unlock()
	return Status{
		Enabled:   true,
		Hostname:  n.hostname,
		State:     n.state,
		AuthURL:   n.authURL,
		URL:       n.url,
		Serving:   n.serving,
		Adopted:   n.url != "" && n.url == n.adopted,
		KeyExpiry: n.expiry,
		Error:     n.err,
	}
}

// Close takes the node off the tailnet.
func (n *Node) Close() error { return n.ts.Close() }

func (n *Node) fail(why string) {
	n.mu.Lock()
	changed := n.err != why
	n.err = why
	if n.state != Running {
		n.state = Failed
	}
	n.mu.Unlock()
	if changed {
		log.Printf("tailnet node: %s", why)
	}
}

// watch follows the node's state for as long as kunai runs. Polled rather than
// streamed: the IPN bus is the richer source, but status is the one call whose
// shape is stable across tsnet releases, and a few seconds is fast enough for a
// sign-in somebody is doing by hand.
func (n *Node) watch(ctx context.Context) {
	lc, err := n.ts.LocalClient()
	if err != nil {
		n.fail(err.Error())
		return
	}
	for {
		st, err := lc.StatusWithoutPeers(ctx)
		if err == nil {
			n.observe(st)
		}
		select {
		case <-ctx.Done():
			return
		case <-time.After(n.pollEvery()):
		}
	}
}

// pollEvery is quick while somebody may be signing in, and slow once there is
// nothing left to notice but an expiring key or a renamed device.
func (n *Node) pollEvery() time.Duration {
	n.mu.Lock()
	defer n.mu.Unlock()
	if n.state == Running {
		return time.Minute
	}
	return 2 * time.Second
}

func (n *Node) observe(st *ipnstate.Status) {
	n.mu.Lock()
	defer n.mu.Unlock()
	switch st.BackendState {
	case "Running":
		n.state, n.authURL = Running, ""
		if u := urlOf(st); u != "" && u != n.url {
			n.url = u
			// Remembered for the next start, which adopts it as this machine's
			// address without waiting on the network.
			_ = os.WriteFile(filepath.Join(n.dir, urlFile), []byte(u+"\n"), 0o600)
			if n.adopted != "" && n.adopted != u {
				log.Printf("tailnet node: this machine is now %s; restart kunai to use that address for push and previews", u)
			}
		}
		if st.Self != nil {
			n.expiry = st.Self.KeyExpiry
		}
	case "NeedsLogin", "NeedsMachineAuth":
		n.state = NeedsLogin
		n.authURL = st.AuthURL
		if st.AuthURL != "" && st.AuthURL != n.saidAuth {
			n.saidAuth = st.AuthURL
			log.Printf("tailnet node: sign this machine in as %q by opening %s", n.hostname, st.AuthURL)
		}
	default:
		if n.state != Failed {
			n.state = Starting
		}
	}
}

// urlOf is the node's https origin, from its MagicDNS name. Port 443 is implied,
// which is the point: one device, one address, no port to remember.
func urlOf(st *ipnstate.Status) string {
	if st == nil || st.Self == nil {
		return ""
	}
	name := strings.TrimSuffix(st.Self.DNSName, ".")
	if name == "" {
		return ""
	}
	return "https://" + name
}

// Hostname turns a machine name into a device name the tailnet accepts: ASCII
// letters, digits and hyphens, at most 63, not starting or ending with a hyphen.
// The machine's own name is the useful part ("Subrahmanyas-MacBook-Pro.local"
// becomes "kunai-subrahmanyas-macbook-pro"), and the nightly channel gets its own
// so a stable and a nightly install on one machine are two devices, not one name
// fought over.
func Hostname(machine, channel string) string {
	if i := strings.IndexByte(machine, '.'); i > 0 {
		machine = machine[:i]
	}
	prefix := "kunai-"
	if channel == "nightly" {
		prefix = "kunai-nightly-"
	}
	var b strings.Builder
	dash := false
	for _, r := range strings.ToLower(machine) {
		switch {
		case r >= 'a' && r <= 'z', r >= '0' && r <= '9':
			b.WriteRune(r)
			dash = false
		default:
			if !dash && b.Len() > 0 {
				b.WriteByte('-')
				dash = true
			}
		}
	}
	name := prefix + strings.Trim(b.String(), "-")
	name = strings.TrimSuffix(name, "-")
	if len(name) > 63 {
		name = strings.TrimRight(name[:63], "-")
	}
	return name
}
