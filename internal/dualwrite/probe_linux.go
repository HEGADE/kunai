package dualwrite

import (
	"os"
	"strconv"
)

// probeProcess reads /proc/<pid>/stat. The CLI records procStart as that file's
// field 22 (start time in clock ticks since boot), verified equal on a live
// process, so a reused pid shows up as a different start time and the entry is
// treated as the dead process's leftover it is. A zombie is not running.
func probeProcess(e entry) procInfo {
	b, err := os.ReadFile("/proc/" + strconv.Itoa(e.PID) + "/stat")
	if err != nil {
		return procInfo{}
	}
	state, ppid, start, ok := parseStat(string(b))
	if !ok || state == "Z" || state == "X" {
		return procInfo{}
	}
	if e.ProcStart != "" && e.ProcStart != start {
		return procInfo{}
	}
	return procInfo{alive: true, ppid: ppid}
}
