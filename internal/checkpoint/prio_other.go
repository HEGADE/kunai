//go:build !linux

package checkpoint

// lowerPriority is Linux-only: there is no IO priority to set elsewhere, and the
// cap and the deadline are what keep a capture bounded on every platform.
func lowerPriority(pid int) {}
