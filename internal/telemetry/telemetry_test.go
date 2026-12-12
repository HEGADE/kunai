package telemetry

import (
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"testing"
)

type sink struct {
	status int
	got    []map[string]any
}

func (s *sink) server(t *testing.T) *httptest.Server {
	t.Helper()
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost || r.URL.Path != "/i/v0/e/" {
			t.Errorf("unexpected %s %s", r.Method, r.URL.Path)
		}
		b, _ := io.ReadAll(r.Body)
		var m map[string]any
		if err := json.Unmarshal(b, &m); err != nil {
			t.Errorf("body is not JSON: %v", err)
		}
		s.got = append(s.got, m)
		w.WriteHeader(s.status)
	}))
	t.Cleanup(srv.Close)
	return srv
}

func env(vals map[string]string) func(string) string {
	return func(k string) string { return vals[k] }
}

func reporter(srv *httptest.Server, e map[string]string) Reporter {
	return Reporter{Key: "phc_test", Host: srv.URL, Client: srv.Client(), Getenv: env(e)}
}

var info = Info{Source: "server", Version: "v1.2.3", Channel: "stable", OS: "linux", Arch: "amd64"}

func TestSendsInstalledOnceThenNothing(t *testing.T) {
	s := &sink{status: 200}
	srv := s.server(t)
	dir := t.TempDir()
	r := reporter(srv, nil)

	ev, err := r.Run(dir, info)
	if err != nil || ev != "kunai_installed" {
		t.Fatalf("first start: %q %v", ev, err)
	}
	ev, err = r.Run(dir, info)
	if err != nil || ev != "" {
		t.Fatalf("second start sent %q %v", ev, err)
	}
	if len(s.got) != 1 {
		t.Fatalf("sent %d events, want 1", len(s.got))
	}
	m := s.got[0]
	if m["api_key"] != "phc_test" || m["event"] != "kunai_installed" {
		t.Fatalf("envelope: %v", m)
	}
	props := m["properties"].(map[string]any)
	if m["distinct_id"] != props["install_id"] || props["install_id"] == "" {
		t.Fatalf("distinct_id must be the install id: %v", m)
	}
}

func TestPayloadIsExactlyTheAllowedKeys(t *testing.T) {
	s := &sink{status: 200}
	srv := s.server(t)
	dir := t.TempDir()
	r := reporter(srv, nil)
	r.Run(dir, info)
	next := info
	next.Version = "v1.3.0"
	r.Run(dir, next)
	if len(s.got) != 2 {
		t.Fatalf("sent %d events, want 2", len(s.got))
	}

	top := keys(s.got[0])
	if want := "api_key,distinct_id,event,properties"; top != want {
		t.Fatalf("envelope keys %s, want %s", top, want)
	}
	installed := "$geoip_disable,$ip,$process_person_profile,arch,channel,install_id,os,source,version"
	if got := keys(s.got[0]["properties"].(map[string]any)); got != installed {
		t.Fatalf("installed keys:\n got %s\nwant %s", got, installed)
	}
	updated := "$geoip_disable,$ip,$process_person_profile,arch,channel,from_version,install_id,os,source,version"
	if got := keys(s.got[1]["properties"].(map[string]any)); got != updated {
		t.Fatalf("updated keys:\n got %s\nwant %s", got, updated)
	}
	p := s.got[1]["properties"].(map[string]any)
	if p["$process_person_profile"] != false || p["$geoip_disable"] != true || p["$ip"] != nil {
		t.Fatalf("privacy flags: %v", p)
	}
	if p["from_version"] != "v1.2.3" || p["version"] != "v1.3.0" || p["source"] != "server" ||
		p["channel"] != "stable" || p["os"] != "linux" || p["arch"] != "amd64" {
		t.Fatalf("values: %v", p)
	}
}

func TestUpdatedOnVersionChangeOnly(t *testing.T) {
	s := &sink{status: 200}
	srv := s.server(t)
	dir := t.TempDir()
	r := reporter(srv, nil)
	r.Run(dir, info)
	next := info
	next.Version = "v2.0.0"
	if ev, _ := r.Run(dir, next); ev != "kunai_updated" {
		t.Fatalf("version change sent %q", ev)
	}
	if ev, _ := r.Run(dir, next); ev != "" {
		t.Fatalf("same version again sent %q", ev)
	}
	if s.got[0]["distinct_id"] != s.got[1]["distinct_id"] {
		t.Fatal("the install id changed between events")
	}
}

func TestNoKeySendsNothingAndWritesNothing(t *testing.T) {
	s := &sink{status: 200}
	srv := s.server(t)
	dir := t.TempDir()
	r := reporter(srv, nil)
	r.Key = ""
	if ev, err := r.Run(dir, info); ev != "" || err != nil {
		t.Fatalf("no key: %q %v", ev, err)
	}
	if len(s.got) != 0 {
		t.Fatal("sent with no key")
	}
	if _, err := os.Stat(filepath.Join(dir, stateFile)); err == nil {
		t.Fatal("wrote an install id with no key")
	}
}

func TestOffSwitches(t *testing.T) {
	for _, e := range []map[string]string{
		{"DO_NOT_TRACK": "1"},
		{"DO_NOT_TRACK": "true"},
		{"KUNAI_TELEMETRY": "0"},
		{"KUNAI_TELEMETRY": "false"},
	} {
		s := &sink{status: 200}
		srv := s.server(t)
		dir := t.TempDir()
		if ev, _ := reporter(srv, e).Run(dir, info); ev != "" || len(s.got) != 0 {
			t.Fatalf("%v: still sent", e)
		}
		if _, err := os.Stat(filepath.Join(dir, stateFile)); err == nil {
			t.Fatalf("%v: wrote an install id while off", e)
		}
	}
	// Values that do not mean "off" leave it on.
	for _, e := range []map[string]string{{"DO_NOT_TRACK": "0"}, {"KUNAI_TELEMETRY": "1"}, {}} {
		if Disabled(env(e)) {
			t.Fatalf("%v read as off", e)
		}
	}
}

func TestMarksSentOnlyOn2xx(t *testing.T) {
	s := &sink{status: 500}
	srv := s.server(t)
	dir := t.TempDir()
	r := reporter(srv, nil)
	if ev, err := r.Run(dir, info); ev != "" || err == nil {
		t.Fatalf("a 500 counted as sent: %q %v", ev, err)
	}
	s.status = 200
	if ev, _ := r.Run(dir, info); ev != "kunai_installed" {
		t.Fatalf("retry at next start sent %q, want kunai_installed", ev)
	}
	if len(s.got) != 2 || s.got[0]["distinct_id"] != s.got[1]["distinct_id"] {
		t.Fatalf("retry must reuse the install id: %v", s.got)
	}
}

func TestUnreachableIsNotSentAndKeyNotInError(t *testing.T) {
	dir := t.TempDir()
	r := Reporter{Key: "phc_secretish", Host: "http://127.0.0.1:1", Client: http.DefaultClient, Getenv: env(nil)}
	_, err := r.Run(dir, info)
	if err == nil {
		t.Fatal("an unreachable host counted as sent")
	}
	if strings.Contains(err.Error(), "phc_secretish") {
		t.Fatal("the key leaked into the error")
	}
	if st := load(filepath.Join(dir, stateFile)); st.Reported != "" || st.InstallID == "" {
		t.Fatalf("state after failure: %+v", st)
	}
}

func keys(m map[string]any) string {
	var ks []string
	for k := range m {
		ks = append(ks, k)
	}
	sort.Strings(ks)
	return strings.Join(ks, ",")
}
