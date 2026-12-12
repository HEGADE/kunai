package power

import (
	"regexp"
	"strconv"
	"strings"
)

// macOS: pmset, ioreg and system_profiler, all readable by an ordinary user.
// The parsers live here, outside the darwin build, so the Linux box tests them
// against captured output (pmset_test.go), the same arrangement as
// thermal_parse.go.

// batt is what `pmset -g batt` says.
type batt struct {
	level    int
	source   string
	charging bool
	minutes  int // the "remaining" figure: to empty, or to full while charging
	state    string
}

var remainingRE = regexp.MustCompile(`(\d+):(\d\d) remaining`)

// parsePmsetBatt reads `pmset -g batt`:
//
//	Now drawing from 'AC Power'
//	 -InternalBattery-0 (id=4653155)	86%; charging; 0:38 remaining present: true
//
// A Mac with no battery (a mini, a Studio) prints only the first line, and that
// is ok=false. A UPS can add its own line; only the internal battery counts.
func parsePmsetBatt(out string) (batt, bool) {
	var b batt
	found := false
	for _, line := range strings.Split(out, "\n") {
		if strings.Contains(line, "Now drawing from") {
			switch {
			case strings.Contains(line, "'Battery Power'"):
				b.source = SourceBattery
			case strings.Contains(line, "'AC Power'"), strings.Contains(line, "'UPS Power'"):
				b.source = SourceAC
			}
			continue
		}
		if !strings.Contains(line, "InternalBattery") {
			continue
		}
		_, rest, ok := strings.Cut(line, "\t")
		if !ok {
			// Some releases use spaces; the level is the first field with a %.
			rest = line
		}
		parts := strings.Split(rest, ";")
		for _, f := range strings.Fields(parts[0]) {
			if strings.HasSuffix(f, "%") {
				if v, err := strconv.Atoi(strings.TrimSuffix(f, "%")); err == nil {
					b.level = clampPct(v)
					found = true
				}
			}
		}
		if len(parts) > 1 {
			b.state = strings.TrimSpace(parts[1])
		}
		if m := remainingRE.FindStringSubmatch(rest); m != nil {
			h, _ := strconv.Atoi(m[1])
			mm, _ := strconv.Atoi(m[2])
			b.minutes = sanitizeMinutes(h*60 + mm)
		}
	}
	if !found {
		return batt{}, false
	}
	b.charging = b.state == "charging" || b.state == "finishing charge"
	if b.source == "" {
		if b.state == "discharging" {
			b.source = SourceBattery
		} else {
			b.source = SourceAC
		}
	}
	if b.source == SourceBattery {
		b.charging = false
	}
	return b, true
}

var wattageRE = regexp.MustCompile(`(?m)^\s*Wattage\s*=\s*(\d+)\s*W`)

// parsePmsetAdapter reads `pmset -g adapter` for the adapter's wattage. "No
// adapter attached." is 0.
func parsePmsetAdapter(out string) int {
	if m := wattageRE.FindStringSubmatch(out); m != nil {
		v, _ := strconv.Atoi(m[1])
		return v
	}
	return 0
}

// ioregBattery is what `ioreg -rn AppleSmartBattery` contributes.
type ioregBattery struct {
	cycles   int
	capacity int // percent of design
}

// ioregInt finds a TOP-LEVEL integer property. The same keys recur inside the
// nested BatteryData dictionary on one line ("CycleCount"=412 with no spaces),
// so the match is anchored to an indented line of its own.
func ioregInt(out, key string) int {
	re := regexp.MustCompile(`(?m)^\s*"` + regexp.QuoteMeta(key) + `" = (\d+)\s*$`)
	if m := re.FindStringSubmatch(out); m != nil {
		v, _ := strconv.Atoi(m[1])
		return v
	}
	return 0
}

// parseIoreg reads cycle count and capacity from `ioreg -rn AppleSmartBattery`.
//
// Capacity has two shapes. On Apple Silicon "MaxCapacity" is already a
// percentage (100) and the real full charge in mAh is "AppleRawMaxCapacity";
// on Intel "MaxCapacity" is the mAh figure itself. A MaxCapacity above 100 can
// only be mAh, which is how the two are told apart.
func parseIoreg(out string) ioregBattery {
	r := ioregBattery{cycles: ioregInt(out, "CycleCount")}
	design := ioregInt(out, "DesignCapacity")
	full := ioregInt(out, "AppleRawMaxCapacity")
	if max := ioregInt(out, "MaxCapacity"); full == 0 && max > 100 {
		full = max
	}
	if full > 0 && design > 0 {
		r.capacity = clampPct((full*100 + design/2) / design)
	}
	return r
}

// parseSPPower reads `system_profiler SPPowerDataType` for the battery's own
// condition and, where macOS states it, its maximum capacity (Apple's own
// figure, which is what System Settings shows, so it wins over a computed one).
func parseSPPower(out string) (condition string, capacity int) {
	for _, line := range strings.Split(out, "\n") {
		k, v, ok := strings.Cut(strings.TrimSpace(line), ":")
		if !ok {
			continue
		}
		v = strings.TrimSpace(v)
		switch k {
		case "Condition":
			condition = v
		case "Maximum Capacity":
			if n, err := strconv.Atoi(strings.TrimSuffix(v, "%")); err == nil {
				capacity = clampPct(n)
			}
		}
	}
	return condition, capacity
}

// darwinStatus folds the four readings into one Status.
func darwinStatus(b batt, adapterW int, io ioregBattery, condition string, spCapacity int) Status {
	st := Status{
		Level:     b.level,
		Source:    b.source,
		Charging:  b.charging,
		Cycles:    io.cycles,
		Capacity:  io.capacity,
		Condition: condition,
	}
	if spCapacity > 0 {
		st.Capacity = spCapacity
	}
	switch {
	case st.Source == SourceBattery:
		st.MinutesLeft = b.minutes
	case st.Charging:
		st.MinutesToFull = b.minutes
	}
	if st.Source == SourceAC {
		st.AdapterW = adapterW
	}
	return st
}
