// Package dualwrite tells whether a conversation kunai is about to drive, or is
// driving, is also open in another `claude` process.
//
// Two processes on one conversation is a real hazard, not a theoretical one:
// measured against CLI 2.1.345, a terminal `claude --resume <id>` and a second
// process resuming the same id BOTH append to the one transcript, neither
// refuses, and each carries on from its own idea of the conversation. Nothing
// fails; the two contexts just diverge in silence, and the file ends up holding
// both branches.
//
// The signals, and why these and not others (all measured, not assumed):
//
//   - The CLI's own process registry, <configDir>/sessions/<pid>.json, written by
//     every running CLI (interactive and -p alike) with its pid, the session id
//     it holds right now, its entrypoint and when it started. This is the
//     primary signal: it is portable (a file, not /proc), it follows an
//     in-terminal /resume or `claude -c` that no command line would show, and
//     it appears the moment a terminal opens a conversation, before it writes.
//     It is NOT removed when a process is killed hard (kunai's own drivers leave
//     dozens behind), so an entry only counts once its pid is proven alive AND
//     proven to be the same process that wrote it (see probe).
//   - Transcript lines whose entrypoint is "cli". An interactive terminal writes
//     "cli" on every line; kunai's driver, and any `claude -p`, write "sdk-cli".
//     The value comes from CLAUDE_CODE_ENTRYPOINT when that is set, so a CLI
//     started from inside another Claude session inherits its parent's value;
//     callers gate this signal on their own environment for that reason.
//
// Rejected: an open file descriptor on the transcript (the CLI opens, appends
// and closes; a live terminal holds no fd on it), a pid or lock file beside the
// transcript (there is none), and the command line (`--resume <id>` is absent
// for `claude -c` and stale after an in-terminal /resume, and the registry
// already covers every case it would).
package dualwrite

import (
	"bufio"
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"
)

// Holder is a live process, not this kunai, with a conversation open.
type Holder struct {
	PID int
	// Terminal is an interactive terminal (entrypoint "cli"). Anything else is
	// another program driving the CLI: a `claude -p`, another kunai, an IDE.
	Terminal bool
	// Since is the last time the process reported activity (its registry
	// status), zero when it did not say.
	Since time.Time
}

// entry is one <configDir>/sessions/<pid>.json, as the CLI writes it.
type entry struct {
	PID        int    `json:"pid"`
	SessionID  string `json:"sessionId"`
	StartedAt  int64  `json:"startedAt"` // unix ms
	ProcStart  string `json:"procStart"` // Linux: /proc/<pid>/stat field 22
	Entrypoint string `json:"entrypoint"`
	UpdatedAt  int64  `json:"updatedAt"`
	StatusAt   int64  `json:"statusUpdatedAt"`
}

// parseEntry decodes a registry file. ok is false for anything that is not a
// usable entry, which is skipped rather than guessed at.
func parseEntry(b []byte) (entry, bool) {
	var e entry
	if json.Unmarshal(b, &e) != nil || e.PID <= 0 || e.SessionID == "" {
		return entry{}, false
	}
	return e, true
}

// procInfo is what the platform can say about a pid.
type procInfo struct {
	alive bool
	ppid  int
}

// probe reports whether the process that wrote e is still running, and its
// parent. A var so tests can describe processes without having any.
//
// "Still running" means the SAME process: a registry file outlives a killed
// CLI, and a pid is reused, so a live pid alone would one day point an old
// entry at an unrelated program and raise a false alarm. Each platform checks
// identity its own way (probe_*.go).
var probe = probeProcess

// selfPID is this process, whose children are kunai's own drivers. A var for
// tests.
var selfPID = os.Getpid()

// RegistryDir is where the CLI keeps its process registry for a config dir
// ("" is the default, ~/.claude, or CLAUDE_CONFIG_DIR when that is set).
func RegistryDir(configDir string) string {
	if configDir == "" {
		configDir = os.Getenv("CLAUDE_CONFIG_DIR")
	}
	if configDir == "" {
		home, err := os.UserHomeDir()
		if err != nil {
			return ""
		}
		configDir = filepath.Join(home, ".claude")
	}
	return filepath.Join(configDir, "sessions")
}

// Scan reads a registry once and returns every live holder by session id.
// ours reports a pid kunai itself runs; those, and any direct child of this
// process, are never holders.
func Scan(dir string, ours func(pid int) bool) map[string][]Holder {
	ents, err := os.ReadDir(dir)
	if err != nil {
		return nil
	}
	out := map[string][]Holder{}
	for _, de := range ents {
		name := de.Name()
		if de.IsDir() || !strings.HasSuffix(name, ".json") {
			continue
		}
		// The file is named for its pid; checking that first skips the CLI's
		// temp and key files without reading them.
		if _, err := strconv.Atoi(strings.TrimSuffix(name, ".json")); err != nil {
			continue
		}
		b, err := os.ReadFile(filepath.Join(dir, name))
		if err != nil || len(b) > 64<<10 {
			continue
		}
		e, ok := parseEntry(b)
		if !ok {
			continue
		}
		if h, ok := holderOf(e, ours); ok {
			out[e.SessionID] = append(out[e.SessionID], h)
		}
	}
	return out
}

// Holders is Scan narrowed to one conversation.
func Holders(dir, sessionID string, ours func(pid int) bool) []Holder {
	if sessionID == "" {
		return nil
	}
	return Scan(dir, ours)[sessionID]
}

// holderOf decides whether one registry entry is a live process that is not
// kunai's own.
func holderOf(e entry, ours func(pid int) bool) (Holder, bool) {
	if e.PID == selfPID || (ours != nil && ours(e.PID)) {
		return Holder{}, false
	}
	pi := probe(e)
	if !pi.alive || descendsFromUs(pi.ppid, ours) {
		return Holder{}, false
	}
	h := Holder{PID: e.PID, Terminal: e.Entrypoint == "cli"}
	at := e.StatusAt
	if e.UpdatedAt > at {
		at = e.UpdatedAt
	}
	if at > 0 {
		h.Since = time.UnixMilli(at)
	}
	return h, true
}

// ForeignWrites counts the lines in chunk an interactive terminal wrote at or
// after cutoff, and returns the newest one's time. chunk is NDJSON appended to
// a transcript; a partial last line is ignored, and a line with no timestamp
// cannot be placed in time and does not count.
func ForeignWrites(chunk []byte, cutoff time.Time) (n int, last time.Time) {
	sc := bufio.NewScanner(bytes.NewReader(chunk))
	sc.Buffer(make([]byte, 0, 64<<10), 16<<20)
	for sc.Scan() {
		line := sc.Bytes()
		// Cheap reject first: most lines are kunai's own and never say "cli".
		if !bytes.Contains(line, []byte(`"entrypoint":"cli"`)) {
			continue
		}
		var l struct {
			Entrypoint string `json:"entrypoint"`
			Timestamp  string `json:"timestamp"`
		}
		if json.Unmarshal(line, &l) != nil || l.Entrypoint != "cli" {
			continue
		}
		ts, err := time.Parse(time.RFC3339Nano, l.Timestamp)
		if err != nil || ts.Before(cutoff) {
			continue
		}
		n++
		if ts.After(last) {
			last = ts
		}
	}
	return n, last
}

// maxAncestry bounds the walk up the process tree. A wrapped account binary
// adds a level or two; anything deeper is not one of kunai's spawns.
const maxAncestry = 6

// parentOf is a pid's parent, 0 when it cannot be read. A var for tests.
var parentOf = parentPID

// descendsFromUs reports whether a process whose parent is ppid was started by
// this kunai, directly or through a wrapper. An account's Bin may be a script
// that runs `claude` as a child rather than exec'ing it, and then the CLI's
// parent is the wrapper (the session's own process), not kunai: without this
// walk kunai's own session would look like somebody else's and hold itself.
func descendsFromUs(ppid int, ours func(pid int) bool) bool {
	for i := 0; i < maxAncestry && ppid > 1; i++ {
		if ppid == selfPID || (ours != nil && ours(ppid)) {
			return true
		}
		ppid = parentOf(ppid)
	}
	return false
}

// CompleteLines trims chunk to its last newline, so a line still being written
// is read next time rather than half now. It returns the bytes kept.
func CompleteLines(chunk []byte) []byte {
	i := bytes.LastIndexByte(chunk, '\n')
	if i < 0 {
		return nil
	}
	return chunk[:i+1]
}

// HasMessage reports whether a transcript holds a message with this uuid. The
// fork that continues kunai's own branch names its last message, and the CLI
// refuses to start at all on a uuid it cannot find; checking first turns that
// into a fork from the newest message instead of no fork.
func HasMessage(path, uuid string) bool {
	if path == "" || uuid == "" {
		return false
	}
	f, err := os.Open(path)
	if err != nil {
		return false
	}
	defer f.Close()
	needle := []byte(`"uuid":"` + uuid + `"`)
	sc := bufio.NewScanner(f)
	sc.Buffer(make([]byte, 0, 64<<10), 64<<20)
	for sc.Scan() {
		if bytes.Contains(sc.Bytes(), needle) {
			return true
		}
	}
	return false
}
