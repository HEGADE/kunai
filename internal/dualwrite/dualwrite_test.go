package dualwrite

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// A real registry entry, as CLI 2.1.346 wrote it for a terminal `claude`.
const terminalEntry = `{"pid":270372,"sessionId":"f3b37980-7283-490d-91f6-d7f7f69fa36c","cwd":"/tmp/dualprobe","startedAt":1797023800802,"procStart":"637750","version":"2.1.346","kind":"interactive","entrypoint":"cli","updatedAt":1797023801083,"status":"idle","statusUpdatedAt":1797023801083}`

// And one kunai's own driver wrote, which says sdk-cli.
const driverEntry = `{"pid":3977,"sessionId":"34369e8e-2534-46b1-b431-1a6f9fa46dee","cwd":"/home/x","startedAt":1797017615148,"procStart":"19138","kind":"interactive","entrypoint":"sdk-cli","updatedAt":1797019354082}`

func TestParseEntry(t *testing.T) {
	e, ok := parseEntry([]byte(terminalEntry))
	if !ok || e.PID != 270372 || e.SessionID != "f3b37980-7283-490d-91f6-d7f7f69fa36c" ||
		e.Entrypoint != "cli" || e.ProcStart != "637750" || e.StartedAt != 1797023800802 {
		t.Fatalf("parsed %+v ok=%v", e, ok)
	}
	for _, bad := range []string{``, `{}`, `{"pid":0,"sessionId":"x"}`, `{"pid":5}`, `not json`} {
		if _, ok := parseEntry([]byte(bad)); ok {
			t.Errorf("%q parsed as an entry", bad)
		}
	}
}

// fakeProcs stands in for the process table.
func fakeProcs(t *testing.T, procs map[int]procInfo) {
	t.Helper()
	old, oldSelf := probe, selfPID
	probe = func(e entry) procInfo { return procs[e.PID] }
	selfPID = 1000
	t.Cleanup(func() { probe, selfPID = old, oldSelf })
}

func writeRegistry(t *testing.T, files map[string]string) string {
	t.Helper()
	dir := t.TempDir()
	for name, body := range files {
		if err := os.WriteFile(filepath.Join(dir, name), []byte(body), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	return dir
}

func TestScanFindsOnlyLiveForeignHolders(t *testing.T) {
	const id = "f3b37980-7283-490d-91f6-d7f7f69fa36c"
	dir := writeRegistry(t, map[string]string{
		"270372.json": terminalEntry,
		"3977.json":   driverEntry,
		// A leftover from a process that was killed hard: same id, dead pid.
		"99.json": `{"pid":99,"sessionId":"` + id + `","entrypoint":"cli"}`,
		// kunai's own driver for this id: a child of kunai.
		"4242.json": `{"pid":4242,"sessionId":"` + id + `","entrypoint":"sdk-cli"}`,
		// One kunai knows by pid even if the parent check could not say.
		"5151.json": `{"pid":5151,"sessionId":"` + id + `","entrypoint":"sdk-cli"}`,
		// Noise the CLI keeps in the same folder.
		"270372.abc.key": "secret",
		"1.json.tmp":     "{",
		"notapid.json":   `{"pid":7,"sessionId":"` + id + `"}`,
		"8.json":         `garbage`,
	})
	fakeProcs(t, map[int]procInfo{
		270372: {alive: true, ppid: 1},
		3977:   {alive: true, ppid: 1},
		4242:   {alive: true, ppid: 1000},
		5151:   {alive: true, ppid: 1},
		7:      {alive: true, ppid: 1},
	})
	ours := func(pid int) bool { return pid == 5151 }

	got := Holders(dir, id, ours)
	if len(got) != 1 || got[0].PID != 270372 || !got[0].Terminal {
		t.Fatalf("holders = %+v, want only the terminal", got)
	}
	if got[0].Since.UnixMilli() != 1797023801083 {
		t.Errorf("since = %v", got[0].Since)
	}
	// The other conversation is held by a non-terminal program.
	other := Holders(dir, "34369e8e-2534-46b1-b431-1a6f9fa46dee", ours)
	if len(other) != 1 || other[0].Terminal {
		t.Fatalf("other = %+v, want one non-terminal holder", other)
	}
	if Holders(dir, "", ours) != nil || Holders(filepath.Join(dir, "missing"), id, ours) != nil {
		t.Error("an empty id or a missing registry must find nothing")
	}
}

func TestParseStat(t *testing.T) {
	// The command name may hold spaces and parentheses; fields count from the
	// last ')'.
	line := "270372 (claude (v1) x) S 270371 270372 270372 34816 270372 4194304 1 0 0 0 5 1 0 0 20 0 11 0 637750 1 2 3\n"
	state, ppid, start, ok := parseStat(line)
	if !ok || state != "S" || ppid != 270371 || start != "637750" {
		t.Fatalf("got %q %d %q %v", state, ppid, start, ok)
	}
	if _, _, _, ok := parseStat("1 (x) S 0"); ok {
		t.Error("a short stat line parsed")
	}
}

func TestParsePS(t *testing.T) {
	ppid, start, ok := parsePS("  4321 Sat Dec 12 02:46:40 2026\n")
	want := time.Date(2026, 12, 12, 2, 46, 40, 0, time.Local)
	if !ok || ppid != 4321 || !start.Equal(want) {
		t.Fatalf("got %d %v %v", ppid, start, ok)
	}
	// Single-digit days are space padded by ps.
	if _, s, ok := parsePS("1 Mon Jan  5 09:01:02 2026"); !ok || s.Day() != 5 {
		t.Fatalf("padded day: %v %v", s, ok)
	}
	if _, _, ok := parsePS(""); ok {
		t.Error("empty parsed")
	}
}

func line(entrypoint string, ts time.Time) string {
	return `{"type":"user","entrypoint":"` + entrypoint + `","timestamp":"` + ts.UTC().Format(time.RFC3339Nano) + `","message":{"content":"x"}}` + "\n"
}

func TestForeignWrites(t *testing.T) {
	now := time.Date(2026, 12, 12, 3, 0, 0, 0, time.UTC)
	cutoff := now.Add(-10 * time.Minute)

	own := line("sdk-cli", now) + line("sdk-cli", now.Add(-time.Second)) + `{"type":"last-prompt","sessionId":"x"}` + "\n"
	if n, _ := ForeignWrites([]byte(own), cutoff); n != 0 {
		t.Errorf("kunai's own lines counted as foreign: %d", n)
	}

	foreign := line("cli", now.Add(-12*time.Second)) + line("cli", now.Add(-2*time.Second))
	n, last := ForeignWrites([]byte(foreign), cutoff)
	if n != 2 || !last.Equal(now.Add(-2*time.Second)) {
		t.Errorf("foreign: n=%d last=%v", n, last)
	}

	mixed := own + line("cli", now.Add(-time.Minute)) + line("sdk-cli", now)
	if n, _ := ForeignWrites([]byte(mixed), cutoff); n != 1 {
		t.Errorf("mixed: n=%d, want 1", n)
	}

	stale := line("cli", now.Add(-time.Hour))
	if n, _ := ForeignWrites([]byte(stale), cutoff); n != 0 {
		t.Errorf("a foreign line older than the window counted: %d", n)
	}

	// No timestamp: cannot be placed in time, so it does not count.
	if n, _ := ForeignWrites([]byte(`{"entrypoint":"cli"}`+"\n"), cutoff); n != 0 {
		t.Errorf("an undated line counted")
	}
	// The value has to be exactly "cli", not merely contain it.
	if n, _ := ForeignWrites([]byte(strings.Replace(line("cli", now), `"cli"`, `"cli-x"`, 1)), cutoff); n != 0 {
		t.Errorf("a different entrypoint counted")
	}
}

func TestCompleteLines(t *testing.T) {
	if got := string(CompleteLines([]byte("a\nb\nhalf"))); got != "a\nb\n" {
		t.Errorf("got %q", got)
	}
	if CompleteLines([]byte("half")) != nil {
		t.Error("a chunk with no newline must keep nothing")
	}
}

func TestHasMessage(t *testing.T) {
	p := filepath.Join(t.TempDir(), "t.jsonl")
	body := `{"type":"assistant","uuid":"ed173648-6490-411b-a924-e7f5988393e8"}` + "\n" + `{"type":"user","uuid":"aaa"}` + "\n"
	if err := os.WriteFile(p, []byte(body), 0o600); err != nil {
		t.Fatal(err)
	}
	if !HasMessage(p, "ed173648-6490-411b-a924-e7f5988393e8") {
		t.Error("present uuid not found")
	}
	if HasMessage(p, "ed173648") || HasMessage(p, "") || HasMessage("", "aaa") {
		t.Error("a prefix, an empty uuid or no path matched")
	}
}

// An account's Bin may be a wrapper that runs claude as a child. That CLI's
// parent is the session's own process, not kunai, and it must still count as
// kunai's: otherwise every session on a wrapped account holds itself.
func TestWrappedSessionIsOurs(t *testing.T) {
	const id = "f3b37980-7283-490d-91f6-d7f7f69fa36c"
	dir := writeRegistry(t, map[string]string{
		"300.json": `{"pid":300,"sessionId":"` + id + `","entrypoint":"sdk-cli"}`,
		"400.json": `{"pid":400,"sessionId":"` + id + `","entrypoint":"cli"}`,
	})
	fakeProcs(t, map[int]procInfo{
		300: {alive: true, ppid: 250}, // claude, child of the wrapper 250
		400: {alive: true, ppid: 380}, // a terminal: shell 380, under login 1
	})
	oldParent := parentOf
	parentOf = func(pid int) int {
		switch pid {
		case 250:
			return 1000 // the wrapper is kunai's child
		case 380:
			return 1
		}
		return 0
	}
	t.Cleanup(func() { parentOf = oldParent })
	// ours names the wrapper, which is the pid the session records.
	ours := func(pid int) bool { return pid == 250 }
	got := Holders(dir, id, ours)
	if len(got) != 1 || got[0].PID != 400 {
		t.Fatalf("holders = %+v, want only the terminal", got)
	}
	// Even without the session's pid, the walk reaches kunai itself.
	got = Holders(dir, id, nil)
	if len(got) != 1 || got[0].PID != 400 {
		t.Fatalf("without ours: holders = %+v, want only the terminal", got)
	}
}
