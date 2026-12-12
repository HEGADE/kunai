package claude

import (
	"slices"
	"testing"
)

// flagValue is the argument after flag, or "" when the flag is absent.
func flagValue(args []string, flag string) string {
	i := slices.Index(args, flag)
	if i < 0 || i+1 >= len(args) {
		return ""
	}
	return args[i+1]
}

// A fork must name the conversation it copies, the new id it continues under,
// and --fork-session; dropping the last one would resume the ORIGINAL and write
// into the very transcript the fork exists to leave alone.
func TestForkArgs(t *testing.T) {
	s := NewSession(Options{Cwd: "/tmp", PermissionMode: "default",
		Resume: "orig-id", SessionID: "new-id", ForkSession: true, ResumeAt: "msg-uuid"})
	args := s.args()
	if flagValue(args, "--resume") != "orig-id" || flagValue(args, "--session-id") != "new-id" {
		t.Fatalf("args = %v", args)
	}
	if !slices.Contains(args, "--fork-session") {
		t.Fatalf("--fork-session missing from %v", args)
	}
	if flagValue(args, "--resume-session-at") != "msg-uuid" {
		t.Fatalf("--resume-session-at missing from %v", args)
	}
}

// Without a message to branch from, the fork carries on from the newest one.
func TestForkArgsWithoutBranchPoint(t *testing.T) {
	s := NewSession(Options{Cwd: "/tmp", PermissionMode: "default",
		Resume: "orig-id", SessionID: "new-id", ForkSession: true})
	args := s.args()
	if !slices.Contains(args, "--fork-session") || slices.Contains(args, "--resume-session-at") {
		t.Fatalf("args = %v", args)
	}
}

// An ordinary resume is untouched: no fork flag, and a stray ResumeAt is not
// sent (it means "truncate", which only a fork may do here).
func TestPlainResumeHasNoForkFlags(t *testing.T) {
	s := NewSession(Options{Cwd: "/tmp", PermissionMode: "default", Resume: "orig-id", ResumeAt: "x"})
	args := s.args()
	if slices.Contains(args, "--fork-session") || slices.Contains(args, "--resume-session-at") {
		t.Fatalf("a plain resume carried fork flags: %v", args)
	}
	if slices.Contains(args, "--session-id") {
		t.Fatalf("a plain resume carried --session-id: %v", args)
	}
}
