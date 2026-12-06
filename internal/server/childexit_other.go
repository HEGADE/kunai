//go:build !linux

package server

import "os/exec"

// diesWithUs is Linux-only: macOS has no parent-death signal. There a clean
// shutdown still stops the child through CommandContext; a hard kill of kunai
// can still leave one behind, which is the honest residue.
func diesWithUs(*exec.Cmd) {}
