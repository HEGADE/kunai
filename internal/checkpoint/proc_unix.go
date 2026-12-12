//go:build unix

package checkpoint

import (
	"os/exec"
	"syscall"
)

// groupAttr puts the child in a process group of its own, so a timeout can kill
// git and every helper it forked in one signal.
func groupAttr() *syscall.SysProcAttr {
	return &syscall.SysProcAttr{Setpgid: true}
}

// killGroup SIGKILLs the child's whole process group (pgid == its pid, from
// Setpgid). Killing only the leader would leave a forked helper holding the pipes
// and the memory.
func killGroup(cmd *exec.Cmd) error {
	if cmd.Process == nil {
		return nil
	}
	if err := syscall.Kill(-cmd.Process.Pid, syscall.SIGKILL); err != nil {
		return cmd.Process.Kill()
	}
	return nil
}
