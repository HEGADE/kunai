package dualwrite

import (
	"strconv"
	"strings"
	"time"
)

// The process-table parsers, platform-neutral so both are tested on every
// platform, though each probe calls only its own (probe_linux.go reads
// /proc/<pid>/stat, probe_unix.go reads ps).

// parsePS reads "  123 Sat Dec 12 02:46:40 2026" (ppid, then lstart in local
// time).
func parsePS(s string) (ppid int, start time.Time, ok bool) {
	f := strings.Fields(s)
	if len(f) < 6 {
		return 0, time.Time{}, false
	}
	ppid, err := strconv.Atoi(f[0])
	if err != nil {
		return 0, time.Time{}, false
	}
	start, err = time.ParseInLocation("Mon Jan 2 15:04:05 2006", strings.Join(f[1:6], " "), time.Local)
	if err != nil {
		return 0, time.Time{}, false
	}
	return ppid, start, true
}

// parseStat pulls state (field 3), ppid (field 4) and starttime (field 22) out
// of /proc/<pid>/stat. The command name in field 2 is parenthesised and may hold
// spaces or parentheses itself, so fields are counted from the LAST ')'.
func parseStat(s string) (state string, ppid int, start string, ok bool) {
	i := strings.LastIndexByte(s, ')')
	if i < 0 {
		return "", 0, "", false
	}
	f := strings.Fields(s[i+1:])
	if len(f) < 20 {
		return "", 0, "", false
	}
	ppid, err := strconv.Atoi(f[1])
	if err != nil {
		return "", 0, "", false
	}
	return f[0], ppid, f[19], true
}
