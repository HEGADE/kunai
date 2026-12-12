// Package power reads the machine's battery, with no admin rights, and decides
// which changes in it are worth telling somebody about.
//
// Reading is platform-split (sysfs on Linux, pmset and ioreg on macOS) but every
// parser is platform-neutral and tested against captured output, so the Mac path
// is proven on a Linux box the same way thermal_parse.go is. A machine with no
// battery (a desktop, a server) is not an error: Read reports ok=false and the
// clients show no Power page at all.
package power

// Status is one reading of the battery. Fields a platform cannot provide are
// zero and the client leaves them out.
type Status struct {
	// Level is the charge, 0 to 100.
	Level int `json:"level"`
	// Source is what the machine is running on: "battery" or "ac".
	Source string `json:"source"`
	// Charging is true while the level is going up. On power and NOT charging is
	// a real state (a charge limit holding it, or simply full).
	Charging bool `json:"charging"`
	// MinutesLeft is how long the battery lasts on its own, while on battery.
	// MinutesToFull is how long until it stops charging, while charging. Zero
	// means "not known yet": both platforms need a minute of history first.
	MinutesLeft   int `json:"minutes_left,omitempty"`
	MinutesToFull int `json:"minutes_to_full,omitempty"`
	// Capacity is the full charge as a percentage of the design capacity, which
	// is how worn the battery is ("91% of new").
	Capacity int `json:"capacity,omitempty"`
	// Cycles is the charge cycle count. Zero is unknown: plenty of Linux
	// firmware reports 0 for "not supported", so it is never shown as a number.
	Cycles int `json:"cycles,omitempty"`
	// Limit is the charge limit in percent (Linux charge_control_end_threshold),
	// read only: changing it needs root, so kunai never writes it.
	Limit int `json:"limit,omitempty"`
	// AdapterW is the connected power adapter's wattage (macOS), 0 when none.
	AdapterW int `json:"adapter_w,omitempty"`
	// Condition is the battery's own health verdict (macOS: "Normal",
	// "Service Recommended"), empty where the platform has none.
	Condition string `json:"condition,omitempty"`
}

// OnBattery reports whether the machine is running on its battery.
func (s Status) OnBattery() bool { return s.Source == SourceBattery }

const (
	SourceBattery = "battery"
	SourceAC      = "ac"
)

// Read takes one reading of this machine's battery. ok is false when the
// machine has no battery, which is the ordinary answer on a desktop or a server
// and never an error.
func Read() (Status, bool) { return readPlatform() }

// clampPct keeps a percentage on the scale the instrument draws.
func clampPct(v int) int {
	if v < 0 {
		return 0
	}
	if v > 100 {
		return 100
	}
	return v
}

// maxMinutes bounds a time estimate. A rate read in the instant a laptop goes
// idle can claim days; anything past this is noise, and "not known" is the
// honest answer.
const maxMinutes = 48 * 60

func sanitizeMinutes(m int) int {
	if m <= 0 || m > maxMinutes {
		return 0
	}
	return m
}
