//go:build linux

package power

import "os"

// sysfsRoot is where the kernel lists power supplies.
const sysfsRoot = "/sys/class/power_supply"

// readPlatform reads sysfs, which costs a handful of small file reads, so it is
// done fresh on every call.
func readPlatform() (Status, bool) {
	return parseSysfs(os.DirFS(sysfsRoot))
}
