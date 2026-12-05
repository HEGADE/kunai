package main

import (
	"os"
	"path/filepath"
	"reflect"
	"testing"
)

func TestOptionsPathReadsEverySpelling(t *testing.T) {
	cases := []struct {
		args []string
		want string
	}{
		{[]string{"-options-file", "~/.kunai/server.json"}, "~/.kunai/server.json"},
		{[]string{"--options-file", "/x.json"}, "/x.json"},
		{[]string{"-addr", "a", "-options-file=/y.json"}, "/y.json"},
		{[]string{"-options-file"}, ""},
		{[]string{"--", "-options-file", "/z.json"}, ""},
		{[]string{"-addr", "options-file"}, ""},
		{nil, ""},
	}
	for _, c := range cases {
		if got := optionsPath(c.args); got != c.want {
			t.Errorf("optionsPath(%q) = %q, want %q", c.args, got, c.want)
		}
	}
}

func TestExpandHome(t *testing.T) {
	if got := expandHome("~/.kunai/server.json", "/Users/me"); got != "/Users/me/.kunai/server.json" {
		t.Errorf("got %q", got)
	}
	if got := expandHome("/abs/x", "/Users/me"); got != "/abs/x" {
		t.Errorf("got %q", got)
	}
	if got := expandHome("~other/x", "/Users/me"); got != "~other/x" {
		t.Errorf("got %q", got)
	}
}

// The file's options come first, so the command line still wins, and its env
// is in place before any flag default reads it.
func TestOptionsFileGoesInFrontAndSetsEnv(t *testing.T) {
	dir := t.TempDir()
	p := filepath.Join(dir, "server.json")
	body := `{"args":["-addr","100.1.2.3:8443","-data","/Users/me/.kunai"],"env":{"KUNAI_TEST_OPT":"yes"},"log":"~/.kunai/kunai.log"}`
	if err := os.WriteFile(p, []byte(body), 0o600); err != nil {
		t.Fatal(err)
	}
	t.Setenv("KUNAI_TEST_OPT", "")
	o, err := loadOptions(p)
	if err != nil {
		t.Fatal(err)
	}
	got := withOptions([]string{"-options-file", p, "-addr", "127.0.0.1:9"}, o)
	want := []string{"-addr", "100.1.2.3:8443", "-data", "/Users/me/.kunai", "-options-file", p, "-addr", "127.0.0.1:9"}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("args = %q, want %q", got, want)
	}
	if os.Getenv("KUNAI_TEST_OPT") != "yes" {
		t.Fatal("env was not applied")
	}
	if o.Log != "~/.kunai/kunai.log" {
		t.Fatalf("log = %q", o.Log)
	}
}

func TestAnOptionsFileCannotNameAnother(t *testing.T) {
	p := filepath.Join(t.TempDir(), "s.json")
	_ = os.WriteFile(p, []byte(`{"args":["-options-file=/elsewhere.json"]}`), 0o600)
	if _, err := loadOptions(p); err == nil {
		t.Fatal("a nested options file was accepted")
	}
}

func TestAMissingOrBrokenFileIsAnError(t *testing.T) {
	dir := t.TempDir()
	if _, err := loadOptions(filepath.Join(dir, "none.json")); err == nil {
		t.Fatal("missing file read as options")
	}
	p := filepath.Join(dir, "bad.json")
	_ = os.WriteFile(p, []byte(`{"args":`), 0o600)
	if _, err := loadOptions(p); err == nil {
		t.Fatal("broken file read as options")
	}
}
