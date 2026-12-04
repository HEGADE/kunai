package tailnode

import (
	"os"
	"path/filepath"
	"testing"
	"time"

	"tailscale.com/ipn/ipnstate"
)

// The device name is the one part of this a person reads, in their tailnet's
// device list beside the machine's own entry, so it has to be recognisably this
// machine and valid as a DNS label.
func TestHostnameIsTheMachineAndAValidLabel(t *testing.T) {
	for _, c := range []struct{ machine, channel, want string }{
		{"Subrahmanyas-MacBook-Pro.local", "stable", "kunai-subrahmanyas-macbook-pro"},
		{"linux-1", "stable", "kunai-linux-1"},
		// Two installs on one machine are two devices, not one name fought over.
		{"linux-1", "nightly", "kunai-nightly-linux-1"},
		// Anything a label cannot hold collapses to one hyphen, never two.
		{"My  Mac (work)", "stable", "kunai-my-mac-work"},
		{"", "stable", "kunai"},
	} {
		if got := Hostname(c.machine, c.channel); got != c.want {
			t.Errorf("Hostname(%q, %q) = %q, want %q", c.machine, c.channel, got, c.want)
		}
	}
	long := Hostname("a-very-long-machine-name-that-goes-on-and-on-well-past-the-dns-label-limit", "nightly")
	if len(long) > 63 || long[len(long)-1] == '-' {
		t.Errorf("Hostname = %q (%d), want at most 63 and no trailing hyphen", long, len(long))
	}
}

// The login link is the whole first-run experience, so it has to come out of
// status where the app can show it, and a node that has joined must remember its
// address for the next start to adopt without waiting on the network.
func TestObservingTheNodeCarriesLoginAndAddress(t *testing.T) {
	dir := t.TempDir()
	n := New(dir, "kunai-test")

	n.observe(&ipnstate.Status{BackendState: "NeedsLogin", AuthURL: "https://login.tailscale.com/a/abc"})
	if st := n.Status(); st.State != NeedsLogin || st.AuthURL != "https://login.tailscale.com/a/abc" {
		t.Fatalf("needs login: %+v", st)
	}
	if n.KnownURL() != "" {
		t.Error("a node that has not joined claims an address")
	}

	exp := time.Now().Add(180 * 24 * time.Hour)
	n.observe(&ipnstate.Status{
		BackendState: "Running",
		Self:         &ipnstate.PeerStatus{DNSName: "kunai-test.tail1234.ts.net.", KeyExpiry: &exp},
	})
	st := n.Status()
	if st.State != Running || st.AuthURL != "" {
		t.Fatalf("running: %+v, want running with the login link gone", st)
	}
	// Port 443 is implied: one device, one address, nothing to remember.
	if st.URL != "https://kunai-test.tail1234.ts.net" {
		t.Errorf("URL = %q", st.URL)
	}
	if st.KeyExpiry == nil || !st.KeyExpiry.Equal(exp) {
		t.Error("the key expiry is not reported, so the link would die with no warning")
	}
	if got := New(dir, "kunai-test").KnownURL(); got != st.URL {
		t.Errorf("next start reads %q, want the address it had", got)
	}
}

// "Adopted" is what tells somebody to restart: a node signed in after kunai
// started is serving, but push and the handoff link still use the old address.
func TestAdoptedOnlyWhenTheNodeIsTheAddressInUse(t *testing.T) {
	n := New(t.TempDir(), "kunai-test")
	n.Adopt("")
	n.observe(&ipnstate.Status{BackendState: "Running", Self: &ipnstate.PeerStatus{DNSName: "kunai-test.t.ts.net."}})
	if n.Status().Adopted {
		t.Error("signed in after start, yet reported as the address in use")
	}
	n.Adopt("https://kunai-test.t.ts.net")
	if !n.Status().Adopted {
		t.Error("started with the node's address, yet not reported as adopted")
	}
}

// tsnet writes tailscaled.state the moment it starts, so a node that has never
// joined anything has one. Treating that file as "signed in before" made every
// boot of an unsigned node wait the full timeout on a login nobody had done --
// caught live, ten seconds on the first run. Only a running node's remembered
// address counts.
func TestAStateFileAloneIsNotASignIn(t *testing.T) {
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "tailscaled.state"), []byte("{}"), 0o600); err != nil {
		t.Fatal(err)
	}
	if got := New(dir, "kunai-test").KnownURL(); got != "" {
		t.Errorf("KnownURL = %q from a state file alone, want nothing", got)
	}
}

// The switch lives in the data dir so it survives updates. A missing or broken
// file is off, never on: the safe reading of "I cannot tell" is not to put
// kunai on a network.
func TestTheSwitchIsRememberedAndDefaultsOff(t *testing.T) {
	dir := t.TempDir()
	if Wanted(dir) {
		t.Fatal("no file, yet the switch reads on")
	}
	if err := SetWanted(dir, true); err != nil {
		t.Fatal(err)
	}
	if !Wanted(dir) {
		t.Error("set on, reads off")
	}
	if err := SetWanted(dir, false); err != nil {
		t.Fatal(err)
	}
	if Wanted(dir) {
		t.Error("set off, reads on")
	}
	if err := os.WriteFile(filepath.Join(dir, prefFile), []byte("{not json"), 0o600); err != nil {
		t.Fatal(err)
	}
	if Wanted(dir) {
		t.Error("a broken file reads as on")
	}
}

// Serving at an address kunai is not using yet is what the restart button is
// for; a node whose address kunai started with needs nothing.
func TestRestartNeededOnlyWhenServingAnAddressNotInUse(t *testing.T) {
	n := New(t.TempDir(), "kunai-test")
	n.Adopt("")
	n.observe(&ipnstate.Status{BackendState: "Running", Self: &ipnstate.PeerStatus{DNSName: "kunai-test.t.ts.net."}})
	if n.Status().RestartNeeded {
		t.Error("asks for a restart before the app is even being served")
	}
	n.mu.Lock()
	n.serving = true
	n.mu.Unlock()
	if !n.Status().RestartNeeded {
		t.Error("serving at an address kunai does not use, and no restart asked for")
	}
	n.Adopt("https://kunai-test.t.ts.net")
	if n.Status().RestartNeeded {
		t.Error("already using this address, yet asks for a restart")
	}
}

// A status update on a node that was never started must not try to fetch a
// certificate: tsnet's LocalClient starts a server that is not running, so it
// would join a real tailnet from inside a test.
func TestAnUnstartedNodeNeverReachesForACertificate(t *testing.T) {
	n := New(t.TempDir(), "kunai-test")
	n.observe(&ipnstate.Status{BackendState: "Running", Self: &ipnstate.PeerStatus{DNSName: "kunai-test.t.ts.net."}})
	n.mu.Lock()
	asked := n.certAsked
	n.mu.Unlock()
	if asked {
		t.Error("an unstarted node asked for a certificate")
	}
	if n.Status().CertReady {
		t.Error("reports a certificate it never fetched")
	}
}

// Off before it was ever started must be safe: tsnet's own Close is not.
func TestClosingANodeThatNeverStartedIsSafe(t *testing.T) {
	n := New(t.TempDir(), "kunai-test")
	if err := n.Close(); err != nil {
		t.Fatal(err)
	}
	if err := n.Close(); err != nil {
		t.Error("a second Close failed")
	}
}
