//go:build !linux && !windows

package dualwrite

import (
	"context"
	"errors"
	"os/exec"
	"strconv"
	"strings"
	"syscall"
	"time"
)

// probeProcess asks the kernel whether the pid exists, then `ps` when it
// started and who its parent is. There is no /proc here, and the CLI's
// procStart is a Linux tick count, so identity is checked the portable way: a
// process that began after the entry was written cannot be the one that wrote
// it, which is exactly what a reused pid looks like. ps prints lstart to the
// second, hence the slack. ps is called by absolute path because launchd's
// PATH is minimal (see stats_darwin.go).
func probeProcess(e entry) procInfo {
	if err := syscall.Kill(e.PID, 0); err != nil && !errors.Is(err, syscall.EPERM) {
		return procInfo{}
	}
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	out, err := exec.CommandContext(ctx, "/bin/ps", "-o", "ppid=,lstart=", "-p", strconv.Itoa(e.PID)).Output()
	if err != nil {
		return procInfo{}
	}
	ppid, start, ok := parsePS(string(out))
	if !ok {
		// Alive but unreadable: say alive. A warning that was not needed is
		// cheaper than two writers nobody was told about, and the pid did pass
		// the kernel's check.
		return procInfo{alive: true}
	}
	if e.StartedAt > 0 && start.After(time.UnixMilli(e.StartedAt).Add(5*time.Second)) {
		return procInfo{}
	}
	return procInfo{alive: true, ppid: ppid}
}

// parentPID asks ps for a pid's parent, 0 when it cannot.
func parentPID(pid int) int {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	out, err := exec.CommandContext(ctx, "/bin/ps", "-o", "ppid=", "-p", strconv.Itoa(pid)).Output()
	if err != nil {
		return 0
	}
	n, err := strconv.Atoi(strings.TrimSpace(string(out)))
	if err != nil {
		return 0
	}
	return n
}
