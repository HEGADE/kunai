package dualwrite

// probeProcess on Windows reports nothing running: kunai does not drive the
// CLI there, and a check it cannot make must not raise an alarm.
func probeProcess(e entry) procInfo { return procInfo{} }

func parentPID(pid int) int { return 0 }
