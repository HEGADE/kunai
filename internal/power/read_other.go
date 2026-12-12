//go:build !linux && !darwin

package power

// readPlatform: no reader on this platform, which reads as "no battery".
func readPlatform() (Status, bool) { return Status{}, false }
