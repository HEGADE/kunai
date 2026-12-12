//go:build darwin

package power

import (
	"context"
	"os/exec"
	"sync"
	"time"
)

// macOS readers, by ABSOLUTE path: launchd's PATH lacks /usr/sbin, which is
// where ioreg and system_profiler live (stats_darwin.go learned the same).
//
// They differ a lot in cost, so they are refreshed at different rates. pmset
// answers in milliseconds and is the reading alerts depend on, so it runs every
// call. The adapter's wattage only matters on power. ioreg's cycle count and
// capacity move over weeks, and system_profiler takes a second or two to say
// "Normal", so those are cached for minutes and an hour.
const (
	pmsetBin          = "/usr/bin/pmset"
	ioregBin          = "/usr/sbin/ioreg"
	systemProfilerBin = "/usr/sbin/system_profiler"

	adapterEvery = time.Minute
	ioregEvery   = 10 * time.Minute
	profileEvery = time.Hour
)

var darwinCache struct {
	mu         sync.Mutex
	adapterW   int
	adapterAt  time.Time
	io         ioregBattery
	ioAt       time.Time
	condition  string
	spCapacity int
	profileAt  time.Time
}

func run(timeout time.Duration, name string, args ...string) string {
	ctx, cancel := context.WithTimeout(context.Background(), timeout)
	defer cancel()
	out, err := exec.CommandContext(ctx, name, args...).Output()
	if err != nil {
		return ""
	}
	return string(out)
}

func readPlatform() (Status, bool) {
	b, ok := parsePmsetBatt(run(3*time.Second, pmsetBin, "-g", "batt"))
	if !ok {
		return Status{}, false
	}
	c := &darwinCache
	c.mu.Lock()
	defer c.mu.Unlock()
	t := time.Now()
	if b.source == SourceAC && t.Sub(c.adapterAt) >= adapterEvery {
		c.adapterW = parsePmsetAdapter(run(3*time.Second, pmsetBin, "-g", "adapter"))
		c.adapterAt = t
	}
	if b.source == SourceBattery {
		c.adapterAt = time.Time{} // re-read the moment it is plugged in again
	}
	if t.Sub(c.ioAt) >= ioregEvery {
		c.io = parseIoreg(run(5*time.Second, ioregBin, "-rn", "AppleSmartBattery"))
		c.ioAt = t
	}
	if t.Sub(c.profileAt) >= profileEvery {
		c.condition, c.spCapacity = parseSPPower(run(15*time.Second, systemProfilerBin, "SPPowerDataType"))
		c.profileAt = t
	}
	return darwinStatus(b, c.adapterW, c.io, c.condition, c.spCapacity), true
}
