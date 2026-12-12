// Package telemetry is kunai's install count, and nothing else.
//
// It answers one question for the owner: how many people installed kunai, and
// which version and platform they are on. So it sends two events, each at most
// once per thing it counts: kunai_installed the first time an install starts,
// and kunai_updated the first time it starts on a new version. Nothing on an
// ordinary start, nothing periodic, nothing about what the install is used for.
//
// The payload is a closed list (see Properties) and that list is the rule:
// no machine names, hostnames, usernames, paths, IPs, session data, accounts,
// providers, counts or timing. Adding any field needs the owner's explicit OK.
//
// A build with no key sends nothing, so source builds and forks are silent;
// DO_NOT_TRACK=1 or KUNAI_TELEMETRY=0 turns it off on a build that has one.
// This is entirely separate from the X-ray export (internal/xrayexport), which
// is the user's own opt-in key and their own PostHog project.
package telemetry

import (
	"bytes"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"time"

	"github.com/google/uuid"
)

// key is the project API key, set at build time:
//
//	-ldflags "-X github.com/hegade/kunai/internal/telemetry.key=$KUNAI_TELEMETRY_KEY"
//
// A PostHog project key is public and write-only by design; it is still not
// committed, so a build nobody stamped stays silent.
var key = ""

// Host is where the count goes.
const Host = "https://us.i.posthog.com"

// stateFile holds the install id and the last version that was reported.
const stateFile = "install.json"

// timeout bounds the one request; boot never waits on it either way.
const timeout = 5 * time.Second

// Info is what this build is. Only these fields ever leave the machine.
type Info struct {
	Source  string // "server" or "desktop"
	Version string
	Channel string // "stable" or "nightly"
	OS      string // runtime.GOOS
	Arch    string // runtime.GOARCH
}

// state is the file in the data dir.
type state struct {
	InstallID string `json:"install_id"`
	// Reported is the version the last ACCEPTED event named. Empty until the
	// first one is accepted, which is what makes "installed" retry at the next
	// start after a failure, and only then.
	Reported string `json:"reported_version,omitempty"`
}

// Reporter sends the count. The zero value is never used directly; Report
// builds the real one and the tests build their own.
type Reporter struct {
	Key    string
	Host   string
	Client *http.Client
	Getenv func(string) string
}

// Report is the server's call: fire and forget, in its own goroutine.
func Report(dataDir string, info Info) {
	r := Reporter{Key: key, Host: Host, Client: &http.Client{Timeout: timeout}, Getenv: os.Getenv}
	go func() { _, _ = r.Run(dataDir, info) }()
}

// Disabled reports whether the environment turned the count off: the
// standard DO_NOT_TRACK, or kunai's own KUNAI_TELEMETRY=0.
func Disabled(getenv func(string) string) bool {
	if v := strings.TrimSpace(getenv("DO_NOT_TRACK")); v != "" && !falsy(v) {
		return true
	}
	if v := strings.TrimSpace(getenv("KUNAI_TELEMETRY")); v != "" && falsy(v) {
		return true
	}
	return false
}

func falsy(v string) bool {
	switch strings.ToLower(v) {
	case "0", "false", "off", "no":
		return true
	}
	return false
}

// Run sends whichever event is due, if any, and returns its name ("" when
// nothing was due or the count is off). Nothing is written when it is off.
func (r Reporter) Run(dataDir string, info Info) (string, error) {
	if r.Key == "" || Disabled(r.Getenv) {
		return "", nil
	}
	path := filepath.Join(dataDir, stateFile)
	st := load(path)
	if st.InstallID == "" {
		st.InstallID = uuid.NewString()
		if err := save(path, st); err != nil {
			// Without a saved id every start would look like a new install,
			// which is the one way this could inflate the count. Send nothing.
			return "", err
		}
	}
	event := ""
	from := ""
	switch {
	case st.Reported == "":
		event = "kunai_installed"
	case st.Reported != info.Version:
		event, from = "kunai_updated", st.Reported
	default:
		return "", nil
	}
	body, err := json.Marshal(map[string]any{
		"api_key":     r.Key,
		"event":       event,
		"distinct_id": st.InstallID,
		"properties":  Properties(st.InstallID, info, from),
	})
	if err != nil {
		return "", err
	}
	res, err := r.Client.Post(strings.TrimRight(r.Host, "/")+"/i/v0/e/", "application/json", bytes.NewReader(body))
	if err != nil {
		return "", fmt.Errorf("install count not sent")
	}
	res.Body.Close()
	if res.StatusCode < 200 || res.StatusCode > 299 {
		return "", fmt.Errorf("install count refused: %d", res.StatusCode)
	}
	st.Reported = info.Version
	return event, save(path, st)
}

// Properties is the whole payload, and the list is closed: see the package
// comment before adding to it. from is set only on kunai_updated.
//
// $process_person_profile false keeps the event anonymous (no person record),
// $geoip_disable skips the location lookup, and $ip null asks that no address
// be stored with it.
func Properties(installID string, info Info, from string) map[string]any {
	p := map[string]any{
		"install_id":              installID,
		"source":                  info.Source,
		"version":                 info.Version,
		"channel":                 channelOf(info.Channel),
		"os":                      info.OS,
		"arch":                    info.Arch,
		"$process_person_profile": false,
		"$geoip_disable":          true,
		"$ip":                     nil,
	}
	if from != "" {
		p["from_version"] = from
	}
	return p
}

// ServerInfo is the server's own Info.
func ServerInfo(version, channel string) Info {
	return Info{Source: "server", Version: version, Channel: channel, OS: runtime.GOOS, Arch: runtime.GOARCH}
}

func channelOf(c string) string {
	if c == "nightly" {
		return "nightly"
	}
	return "stable"
}

func load(path string) state {
	var st state
	if b, err := os.ReadFile(path); err == nil {
		_ = json.Unmarshal(b, &st)
	}
	return st
}

func save(path string, st state) error {
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return err
	}
	b, _ := json.MarshalIndent(st, "", "  ")
	tmp := path + ".tmp"
	if err := os.WriteFile(tmp, b, 0o600); err != nil {
		return err
	}
	return os.Rename(tmp, path)
}
