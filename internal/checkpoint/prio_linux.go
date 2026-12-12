package checkpoint

import (
	"syscall"

	"golang.org/x/sys/unix"
)

// lowerPriority runs the child at nice 19 and in the idle IO class, so a capture
// only gets the CPU and the disk when nothing else wants them. Best-effort: a
// refusal leaves it at normal priority, which is what it had before.
func lowerPriority(pid int) {
	_ = syscall.Setpriority(syscall.PRIO_PROCESS, pid, 19)
	// ioprio_set(IOPRIO_WHO_PROCESS, pid, IOPRIO_CLASS_IDLE << IOPRIO_CLASS_SHIFT)
	const whoProcess, classIdle, classShift = 1, 3, 13
	_, _, _ = unix.Syscall(unix.SYS_IOPRIO_SET, whoProcess, uintptr(pid), classIdle<<classShift)
}
