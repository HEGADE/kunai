package main

import (
	"encoding/json"
	"fmt"
	"log"
	"os"
	"os/user"
	"path/filepath"
	"strings"
)

// The options file: startup options read from a file instead of the command
// line, for a service whose command line cannot carry them.
//
// The Mac app runs this server as its own background agent, and the agent's
// launchd plist lives inside the signed app, so it is the same for every
// person who installs the app: it can say "-options-file ~/.kunai/server.json"
// and nothing else. Each person's real options (the address an earlier
// install bound, its certificate, its -public-url, the PATH that finds their
// claude) were in THEIR old service file, and the app carries them over into
// this one. launchd expands nothing in a plist, so "~/" is expanded here.
//
//	{"args": ["-addr", "127.0.0.1:8443", "-data", "/Users/me/.kunai"],
//	 "env":  {"PATH": "/Users/me/.local/bin:/usr/bin:/bin"},
//	 "log":  "/Users/me/.kunai/kunai.log"}
//
// The file's args go IN FRONT of the command line's, so a flag given on the
// command line still wins. env is applied before any flag default is read
// (several defaults come from KUNAI_* variables). log is where stdout and
// stderr go, since a static plist cannot name a per-person log file either.
// A missing file is not fatal: the server starts on its defaults and says so,
// because a service that cannot start is worse than one on the wrong options.

type serverOptions struct {
	Args []string          `json:"args"`
	Env  map[string]string `json:"env"`
	Log  string            `json:"log"`
}

const optionsFlag = "options-file"

// optionsPath finds -options-file's value in args (any of the spellings the
// flag package accepts), or "".
func optionsPath(args []string) string {
	for i, a := range args {
		if a == "--" {
			return ""
		}
		name, value, inline := strings.Cut(strings.TrimLeft(a, "-"), "=")
		if !strings.HasPrefix(a, "-") || name != optionsFlag {
			continue
		}
		if inline {
			return value
		}
		if i+1 < len(args) {
			return args[i+1]
		}
	}
	return ""
}

// expandHome turns a leading "~/" into home.
func expandHome(p, home string) string {
	if p == "~" {
		return home
	}
	if rest, ok := strings.CutPrefix(p, "~/"); ok && home != "" {
		return filepath.Join(home, rest)
	}
	return p
}

// homeDir is $HOME, or the account's home when a service manager started us
// without one.
func homeDir() string {
	if h := os.Getenv("HOME"); h != "" {
		return h
	}
	if u, err := user.Current(); err == nil {
		return u.HomeDir
	}
	return ""
}

// loadOptions reads and checks the file at path.
func loadOptions(path string) (*serverOptions, error) {
	b, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	var o serverOptions
	if err := json.Unmarshal(b, &o); err != nil {
		return nil, fmt.Errorf("%s: %w", path, err)
	}
	for _, a := range o.Args {
		if name, _, _ := strings.Cut(strings.TrimLeft(a, "-"), "="); strings.HasPrefix(a, "-") && name == optionsFlag {
			return nil, fmt.Errorf("%s: an options file cannot name another one", path)
		}
	}
	return &o, nil
}

// withOptions returns the command line to parse: the file's args, then the
// given ones. The file's env is applied as a side effect. nil options leave
// args as they are.
func withOptions(args []string, o *serverOptions) []string {
	if o == nil {
		return args
	}
	for k, v := range o.Env {
		if k != "" {
			_ = os.Setenv(k, v)
		}
	}
	out := make([]string, 0, len(o.Args)+len(args))
	out = append(out, o.Args...)
	return append(out, args...)
}

// applyOptionsFile is run first thing in main: it finds -options-file on the
// command line, loads it, and rewrites os.Args so the ordinary flag parse sees
// the file's options. Returns where the log should go, or "".
func applyOptionsFile() string {
	p := optionsPath(os.Args[1:])
	if p == "" {
		return ""
	}
	p = expandHome(p, homeDir())
	o, err := loadOptions(p)
	if err != nil {
		log.Printf("options: %v; starting on the defaults", err)
		return ""
	}
	os.Args = append([]string{os.Args[0]}, withOptions(os.Args[1:], o)...)
	return expandHome(o.Log, homeDir())
}

// redirectLog sends stdout, stderr and the log package to path, appending.
// Failure leaves them where they were.
func redirectLog(path string) {
	if path == "" {
		return
	}
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		log.Printf("options: log %s: %v", path, err)
		return
	}
	f, err := os.OpenFile(path, os.O_CREATE|os.O_WRONLY|os.O_APPEND, 0o600)
	if err != nil {
		log.Printf("options: log %s: %v", path, err)
		return
	}
	redirectStd(f)
	log.SetOutput(os.Stderr)
}
