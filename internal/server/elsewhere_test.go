//go:build !windows

package server

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
	"testing"
	"time"

	"github.com/hegade/kunai/internal/session"
)

// orphanSleeper starts a process that is NOT a child of this one (its parent
// shell exits at once), which is what a terminal `claude` looks like from
// kunai: alive, and not kunai's own. Killed at cleanup; it is ours.
func orphanSleeper(t *testing.T) int {
	t.Helper()
	out, err := exec.Command("sh", "-c", "sleep 60 >/dev/null 2>&1 & echo $!").Output()
	if err != nil {
		t.Fatal(err)
	}
	pid, err := strconv.Atoi(strings.TrimSpace(string(out)))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = syscall.Kill(pid, syscall.SIGKILL) })
	return pid
}

// elsewhereFixture is a config dir holding one conversation and a registry
// that says a terminal has it open.
func elsewhereFixture(t *testing.T) (cfg, id, cwd string, pid int) {
	t.Helper()
	cfg = t.TempDir()
	t.Setenv("CLAUDE_CONFIG_DIR", cfg)
	id = "f3b37980-7283-490d-91f6-d7f7f69fa36c"
	cwd = t.TempDir()
	proj := filepath.Join(cfg, "projects", "-tmp-x")
	if err := os.MkdirAll(proj, 0o755); err != nil {
		t.Fatal(err)
	}
	line := `{"type":"user","entrypoint":"cli","cwd":"` + cwd + `","sessionId":"` + id + `","timestamp":"` + time.Now().UTC().Format(time.RFC3339Nano) + `","message":{"role":"user","content":"hi"}}` + "\n"
	if err := os.WriteFile(filepath.Join(proj, id+".jsonl"), []byte(line), 0o600); err != nil {
		t.Fatal(err)
	}
	pid = orphanSleeper(t)
	reg := filepath.Join(cfg, "sessions")
	if err := os.MkdirAll(reg, 0o700); err != nil {
		t.Fatal(err)
	}
	entry := `{"pid":` + strconv.Itoa(pid) + `,"sessionId":"` + id + `","entrypoint":"cli","kind":"interactive"}`
	if err := os.WriteFile(filepath.Join(reg, strconv.Itoa(pid)+".json"), []byte(entry), 0o600); err != nil {
		t.Fatal(err)
	}
	return cfg, id, cwd, pid
}

// Case 1: resuming a conversation a terminal has open is refused, with a body
// that says so and names the process, when the client asked to be told.
func TestResumeOpenElsewhereReturnsWarning(t *testing.T) {
	_, id, cwd, pid := elsewhereFixture(t)
	orig := lookCLI
	t.Cleanup(func() { lookCLI = orig })
	lookCLI = func(string) (string, error) { return "/usr/bin/claude", nil }

	s := New(Config{DataDir: t.TempDir()}, session.NewManager())
	body := `{"cwd":"` + cwd + `","resume":"` + id + `","check_elsewhere":true}`
	rec := httptest.NewRecorder()
	s.handleCreateSession(rec, httptest.NewRequest(http.MethodPost, "/api/sessions", strings.NewReader(body)))
	if rec.Code != http.StatusConflict {
		t.Fatalf("status = %d, body %s", rec.Code, rec.Body)
	}
	var got struct {
		Error     string             `json:"error"`
		Elsewhere *session.Elsewhere `json:"elsewhere"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &got); err != nil {
		t.Fatal(err)
	}
	if got.Elsewhere == nil || !got.Elsewhere.Terminal || got.Elsewhere.PID != pid {
		t.Fatalf("elsewhere = %+v", got.Elsewhere)
	}
	if !strings.Contains(got.Error, "open in a terminal") {
		t.Errorf("error = %q", got.Error)
	}
	if len(s.mgr.List()) != 0 {
		t.Fatal("a session was started anyway")
	}
}

// The /kunai handoff opens its link while the terminal is still closing; that
// terminal must not be reported.
func TestHandoffSuppressesTheWarning(t *testing.T) {
	cfg, id, _, _ := elsewhereFixture(t)
	s := New(Config{DataDir: t.TempDir()}, session.NewManager())
	if e, _, _ := s.openElsewhere(cfg, id); e == nil {
		t.Fatal("the live terminal was not found")
	}
	s.dual.noteHandoff(id)
	if e, _, _ := s.openElsewhere(cfg, id); e != nil {
		t.Fatalf("a handed-off conversation warned: %+v", e)
	}
	// Another conversation is unaffected by that handoff.
	if !s.dual.handedOff(id) || s.dual.handedOff("other") {
		t.Fatal("handoff record is wrong")
	}
}

// Once the terminal has exited, nothing is reported: a just-closed terminal
// (the ordinary "I closed it there") never blocks a resume.
func TestExitedTerminalIsNotReported(t *testing.T) {
	cfg, id, _, pid := elsewhereFixture(t)
	_ = syscall.Kill(pid, syscall.SIGKILL)
	s := New(Config{DataDir: t.TempDir()}, session.NewManager())
	deadline := time.Now().Add(2 * time.Second)
	for {
		e, _, _ := s.openElsewhere(cfg, id)
		if e == nil {
			return
		}
		if time.Now().After(deadline) {
			t.Fatalf("a dead process is still reported: %+v", e)
		}
		time.Sleep(20 * time.Millisecond)
	}
}

func TestReadFromTracksCompleteLines(t *testing.T) {
	p := filepath.Join(t.TempDir(), "t.jsonl")
	if err := os.WriteFile(p, []byte("a\nb\npart"), 0o600); err != nil {
		t.Fatal(err)
	}
	chunk, next := readFrom(p, 0)
	if string(chunk) != "a\nb\n" || next != 4 {
		t.Fatalf("chunk %q next %d", chunk, next)
	}
	// The partial line is read once it is finished, and only once.
	f, _ := os.OpenFile(p, os.O_APPEND|os.O_WRONLY, 0)
	_, _ = f.WriteString("ial\nc\n")
	f.Close()
	chunk, next = readFrom(p, next)
	if string(chunk) != "partial\nc\n" || next != 14 {
		t.Fatalf("chunk %q next %d", chunk, next)
	}
	if chunk, n2 := readFrom(p, next); chunk != nil || n2 != next {
		t.Fatalf("nothing new read %q", chunk)
	}
	// A file that shrank was replaced: start over from its end.
	_ = os.WriteFile(p, []byte("x\n"), 0o600)
	if chunk, n3 := readFrom(p, next); chunk != nil || n3 != 2 {
		t.Fatalf("shrunk file: %q %d", chunk, n3)
	}
}

func TestLastAssistantBefore(t *testing.T) {
	p := filepath.Join(t.TempDir(), "t.jsonl")
	body := `{"type":"assistant","uuid":"one"}` + "\n" +
		`{"type":"assistant","uuid":"side","isSidechain":true}` + "\n" +
		`{"type":"user","uuid":"u"}` + "\n"
	limit := int64(len(body))
	body += `{"type":"assistant","uuid":"after-kunai-opened-it"}` + "\n"
	if err := os.WriteFile(p, []byte(body), 0o600); err != nil {
		t.Fatal(err)
	}
	if got := lastAssistantBefore(p, limit); got != "one" {
		t.Fatalf("got %q, want the last top-level message before the limit", got)
	}
	if lastAssistantBefore(p, 0) != "" || lastAssistantBefore("", 10) != "" {
		t.Fatal("no limit or no path must find nothing")
	}
}

// Case 2, the server half: a session kunai is driving finds the terminal that
// opened its conversation, but not during a handoff, not once dismissed, and
// finds a terminal's appended lines even when no process owns up.
func TestCheckElsewhereSignals(t *testing.T) {
	cfg, id, cwd, pid := elsewhereFixture(t)
	s := New(Config{DataDir: t.TempDir()}, session.NewManager())
	// A session whose CLI never starts: only its id and account are read here.
	sess, err := s.mgr.Create(t.Context(), session.CreateOptions{
		Cwd: cwd, Resume: id, Bin: "/bin/false", Env: map[string]string{"CLAUDE_CONFIG_DIR": cfg},
	})
	if err != nil {
		t.Fatal(err)
	}
	s.watchSession(sess, nil)

	e, _ := s.checkElsewhere(sess)
	if e == nil || e.PID != pid || !e.Terminal {
		t.Fatalf("live terminal: got %+v", e)
	}

	// A handoff in progress is not reported.
	s.dual.noteHandoff(id)
	if e, _ := s.checkElsewhere(sess); e != nil {
		t.Fatalf("during a handoff: got %+v", e)
	}
	s.dual.mu.Lock()
	delete(s.dual.handoffs, id)
	// Dismissed: that process is ignored from now on.
	s.dual.state(id).dismissed[pid] = true
	s.dual.mu.Unlock()
	if e, _ := s.checkElsewhere(sess); e != nil {
		t.Fatalf("dismissed process: got %+v", e)
	}

	// No process owns up (it has gone, or its registry is elsewhere), but a
	// terminal appended to the transcript just now.
	_ = syscall.Kill(pid, syscall.SIGKILL)
	time.Sleep(100 * time.Millisecond)
	p := transcriptPath(cfg, id)
	f, err := os.OpenFile(p, os.O_APPEND|os.O_WRONLY, 0)
	if err != nil {
		t.Fatal(err)
	}
	_, _ = f.WriteString(`{"type":"user","entrypoint":"sdk-cli","timestamp":"` + time.Now().UTC().Format(time.RFC3339Nano) + `"}` + "\n")
	_, _ = f.WriteString(`{"type":"user","entrypoint":"cli","timestamp":"` + time.Now().UTC().Format(time.RFC3339Nano) + `"}` + "\n")
	f.Close()
	e, at := s.checkElsewhere(sess)
	if e == nil || !e.Terminal || e.PID != 0 || time.Since(at) > time.Minute {
		t.Fatalf("foreign write: got %+v at %v", e, at)
	}
	// Read once: the same lines are not reported again.
	if e, _ := s.checkElsewhere(sess); e != nil {
		t.Fatalf("the same lines counted twice: %+v", e)
	}
	// kunai's own lines are never foreign.
	f, _ = os.OpenFile(p, os.O_APPEND|os.O_WRONLY, 0)
	_, _ = f.WriteString(`{"type":"assistant","entrypoint":"sdk-cli","timestamp":"` + time.Now().UTC().Format(time.RFC3339Nano) + `"}` + "\n")
	f.Close()
	if e, _ := s.checkElsewhere(sess); e != nil {
		t.Fatalf("kunai's own line counted: %+v", e)
	}
}
