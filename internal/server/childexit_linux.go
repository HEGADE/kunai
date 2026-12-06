package server

import (
	"os/exec"
	"syscall"
)

// diesWithUs makes a supervised child exit when kunai does, however kunai
// ends. CommandContext only kills it on a clean shutdown; a SIGKILL, an OOM
// kill or a crash never runs that code, and the child was left running under
// init with its port still bound. That is how a stopped kunai left a sidecar
// behind that the next one's preview list then offered as somebody's server.
func diesWithUs(cmd *exec.Cmd) {
	if cmd.SysProcAttr == nil {
		cmd.SysProcAttr = &syscall.SysProcAttr{}
	}
	cmd.SysProcAttr.Pdeathsig = syscall.SIGTERM
}
