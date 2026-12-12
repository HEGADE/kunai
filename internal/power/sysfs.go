package power

import (
	"io/fs"
	"sort"
	"strconv"
	"strings"
)

// Linux: /sys/class/power_supply, which any user may read.
//
// Each entry is a directory with a "type". A laptop has one Battery and one or
// more adapters (Mains, or USB/USB_C for a USB-C charger), each with "online".
// Two traps decide the shape:
//
//   - A wireless mouse or a phone on a cable is also a Battery, with
//     scope=Device. That is not the machine's battery and is skipped, or a
//     desktop with a mouse would grow a Power page.
//   - "Not charging" while an adapter is online is a real state, not a fault:
//     a charge limit (charge_control_end_threshold) holding the battery, which
//     is how this box sits at 80% on power.
//
// The parser takes an fs.FS so it is tested against a captured tree rather than
// the machine running the test.

// parseSysfs reads a power_supply tree. ok is false when there is no system
// battery in it.
func parseSysfs(fsys fs.FS) (Status, bool) {
	entries, err := fs.ReadDir(fsys, ".")
	if err != nil {
		return Status{}, false
	}
	names := make([]string, 0, len(entries))
	for _, e := range entries {
		names = append(names, e.Name())
	}
	sort.Strings(names) // BAT0 before BAT1, whatever order the kernel listed

	read := func(dir, file string) string {
		b, err := fs.ReadFile(fsys, dir+"/"+file)
		if err != nil {
			return ""
		}
		return strings.TrimSpace(string(b))
	}
	num := func(dir, file string) int64 {
		v, err := strconv.ParseInt(read(dir, file), 10, 64)
		if err != nil {
			return 0
		}
		return v
	}

	battery := ""
	sawAdapter, online := false, false
	for _, n := range names {
		typ := read(n, "type")
		switch {
		case typ == "Battery":
			if strings.EqualFold(read(n, "scope"), "Device") || read(n, "present") == "0" {
				continue
			}
			if battery == "" {
				battery = n
			}
		case typ != "":
			if v := read(n, "online"); v != "" {
				sawAdapter = true
				if v != "0" {
					online = true
				}
			}
		}
	}
	if battery == "" {
		return Status{}, false
	}

	status := read(battery, "status")
	st := Status{Charging: status == "Charging"}

	// Where the power comes from. An adapter's online flag is the authority;
	// only a machine that exposes no adapter at all falls back to the battery's
	// own word for it.
	switch {
	case sawAdapter && online:
		st.Source = SourceAC
	case sawAdapter:
		st.Source = SourceBattery
	case status == "Discharging":
		st.Source = SourceBattery
	default:
		st.Source = SourceAC
	}
	if st.Source == SourceBattery {
		st.Charging = false
	}

	// Energy (µWh, µW) or charge (µAh, µA): a battery reports one pair or the
	// other, never needs both.
	nowE, fullE, designE, rate := num(battery, "energy_now"), num(battery, "energy_full"), num(battery, "energy_full_design"), num(battery, "power_now")
	if fullE == 0 {
		nowE, fullE, designE, rate = num(battery, "charge_now"), num(battery, "charge_full"), num(battery, "charge_full_design"), num(battery, "current_now")
	}
	if rate < 0 {
		rate = -rate // some drivers sign the current by direction
	}

	if c := read(battery, "capacity"); c != "" {
		v, _ := strconv.Atoi(c)
		st.Level = clampPct(v)
	} else if fullE > 0 {
		st.Level = clampPct(int(nowE * 100 / fullE))
	}
	if fullE > 0 && designE > 0 {
		st.Capacity = clampPct(int((fullE*100 + designE/2) / designE))
	}
	if c := num(battery, "cycle_count"); c > 0 {
		st.Cycles = int(c)
	}
	if l := num(battery, "charge_control_end_threshold"); l > 0 && l < 100 {
		st.Limit = int(l)
	}

	if rate > 0 && fullE > 0 {
		switch {
		case st.Source == SourceBattery:
			st.MinutesLeft = sanitizeMinutes(int(nowE * 60 / rate))
		case st.Charging:
			target := fullE
			if st.Limit > 0 {
				target = fullE * int64(st.Limit) / 100
			}
			if target > nowE {
				st.MinutesToFull = sanitizeMinutes(int((target - nowE) * 60 / rate))
			}
		}
	}
	return st, true
}
