package power

import (
	"testing"
	"testing/fstest"
)

// supply builds a power_supply directory from file -> contents.
func supply(fsys fstest.MapFS, dir string, files map[string]string) {
	for k, v := range files {
		fsys[dir+"/"+k] = &fstest.MapFile{Data: []byte(v + "\n")}
	}
}

// Captured from the Linux laptop this was written on: on power, held at its 80%
// charge limit, reporting cycle_count 0 (unsupported, not new).
func asusOnPower() fstest.MapFS {
	fsys := fstest.MapFS{}
	supply(fsys, "ACAD", map[string]string{"type": "Mains", "online": "1"})
	supply(fsys, "BAT1", map[string]string{
		"type": "Battery", "status": "Not charging", "present": "1",
		"capacity": "80", "capacity_level": "Normal", "cycle_count": "0",
		"charge_now": "2029000", "charge_full": "2536000", "charge_full_design": "4110000",
		"current_now": "0", "voltage_now": "11809000",
		"charge_control_end_threshold": "80", "technology": "Li-ion",
	})
	return fsys
}

func TestSysfsOnPowerHeldAtLimit(t *testing.T) {
	st, ok := parseSysfs(asusOnPower())
	if !ok {
		t.Fatal("a laptop battery read as no battery")
	}
	want := Status{Level: 80, Source: SourceAC, Capacity: 62, Limit: 80}
	if st != want {
		t.Fatalf("got %+v, want %+v", st, want)
	}
}

func TestSysfsOnBatteryEstimatesTimeLeft(t *testing.T) {
	fsys := asusOnPower()
	supply(fsys, "ACAD", map[string]string{"online": "0"})
	supply(fsys, "BAT1", map[string]string{
		"status": "Discharging", "capacity": "18", "charge_now": "456480",
		"current_now": "912960", // half the remaining charge an hour: 30 min
		"cycle_count": "183",
	})
	st, ok := parseSysfs(fsys)
	if !ok || st.Source != SourceBattery || st.Level != 18 || st.Charging {
		t.Fatalf("got %+v", st)
	}
	if st.MinutesLeft != 30 || st.MinutesToFull != 0 {
		t.Fatalf("minutes left %d to full %d, want 30 and 0", st.MinutesLeft, st.MinutesToFull)
	}
	if st.Cycles != 183 {
		t.Fatalf("cycles %d", st.Cycles)
	}
}

// Charging stops at the limit, so time to full is time to the LIMIT.
func TestSysfsChargingCountsToTheLimit(t *testing.T) {
	fsys := fstest.MapFS{}
	supply(fsys, "AC", map[string]string{"type": "Mains", "online": "1"})
	supply(fsys, "BAT0", map[string]string{
		"type": "Battery", "status": "Charging", "capacity": "40",
		"energy_now": "20000000", "energy_full": "50000000", "energy_full_design": "55000000",
		"power_now": "20000000", "charge_control_end_threshold": "80",
	})
	st, _ := parseSysfs(fsys)
	// 40 Wh to go to 80% of 50 Wh is 20 Wh at 20 W: an hour.
	if !st.Charging || st.MinutesToFull != 60 || st.Capacity != 91 {
		t.Fatalf("got %+v", st)
	}
}

// A desktop with a wireless mouse has a Battery, scope=Device. It is not the
// machine's, and the machine has no Power page.
func TestSysfsPeripheralBatteryIsNotTheMachines(t *testing.T) {
	fsys := fstest.MapFS{}
	supply(fsys, "hidpp_battery_0", map[string]string{"type": "Battery", "scope": "Device", "capacity": "55", "status": "Discharging"})
	if st, ok := parseSysfs(fsys); ok {
		t.Fatalf("mouse battery read as the machine's: %+v", st)
	}
}

func TestSysfsNoBatteryIsNotAnError(t *testing.T) {
	fsys := fstest.MapFS{}
	supply(fsys, "AC", map[string]string{"type": "Mains", "online": "1"})
	if _, ok := parseSysfs(fsys); ok {
		t.Fatal("a desktop read as having a battery")
	}
	if _, ok := parseSysfs(fstest.MapFS{}); ok {
		t.Fatal("an empty tree read as having a battery")
	}
}

// With no adapter entry at all, the battery's own status is all there is.
func TestSysfsWithoutAnAdapterTrustsTheBatteryStatus(t *testing.T) {
	fsys := fstest.MapFS{}
	supply(fsys, "BAT0", map[string]string{"type": "Battery", "status": "Discharging", "capacity": "50"})
	if st, _ := parseSysfs(fsys); st.Source != SourceBattery {
		t.Fatalf("got %+v", st)
	}
	supply(fsys, "BAT0", map[string]string{"status": "Full", "capacity": "100"})
	if st, _ := parseSysfs(fsys); st.Source != SourceAC {
		t.Fatalf("got %+v", st)
	}
}

// --- macOS, from realistic captures ---

const pmsetCharging = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=4653155)\t86%; charging; 0:38 remaining present: true\n"
const pmsetOnBattery = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=4653155)\t64%; discharging; 1:45 remaining present: true\n"
const pmsetNoEstimate = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=4653155)\t64%; discharging; (no estimate) present: true\n"
const pmsetHeld = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=4653155)\t80%; AC attached; not charging present: true\n"
const pmsetMini = "Now drawing from 'AC Power'\n"

const pmsetAdapter = ` Wattage = 96W
 SourceID = 2
 Family Code = 0xe000400a
 Serial Number = C04123403V6Q6HNA4
 Adapter ID = 0x0000
 Hardware Version = 1.0
 Firmware Version = 01070057
`

// Abridged from an Apple Silicon MacBook Pro. MaxCapacity is a percentage
// there; the mAh figure is AppleRawMaxCapacity. The nested BatteryData repeats
// CycleCount on one line, which must not be the one read.
const ioregAppleSilicon = `+-o AppleSmartBattery  <class AppleSmartBattery, id 0x100000a1c, registered, matched, active, busy 0 (0 ms), retain 9>
    {
      "PostChargeWaitSeconds" = 120
      "AppleRawCurrentCapacity" = 3912
      "AppleRawMaxCapacity" = 6343
      "MaxCapacity" = 100
      "CurrentCapacity" = 86
      "DesignCapacity" = 6970
      "CycleCount" = 412
      "BatteryData" = {"CycleCount"=999,"DesignCapacity"=1}
      "ExternalConnected" = Yes
      "IsCharging" = Yes
    }
`

const ioregIntel = `+-o AppleSmartBattery  <class AppleSmartBattery>
    {
      "MaxCapacity" = 5103
      "DesignCapacity" = 5770
      "CycleCount" = 233
    }
`

const spPower = `Power:

    Battery Information:

      Model Information:
          Manufacturer: SMP
          Device Name: bq40z651
      Charge Information:
          The battery's charge is below the warning level: No
          Fully Charged: No
          Charging: Yes
          State of Charge (%): 86
      Health Information:
          Cycle Count: 412
          Condition: Normal
          Maximum Capacity: 91%
`

func TestPmsetBatt(t *testing.T) {
	cases := []struct {
		name, out string
		want      batt
	}{
		{"charging", pmsetCharging, batt{level: 86, source: SourceAC, charging: true, minutes: 38, state: "charging"}},
		{"on battery", pmsetOnBattery, batt{level: 64, source: SourceBattery, minutes: 105, state: "discharging"}},
		{"no estimate", pmsetNoEstimate, batt{level: 64, source: SourceBattery, state: "discharging"}},
		{"held", pmsetHeld, batt{level: 80, source: SourceAC, state: "AC attached"}},
	}
	for _, c := range cases {
		got, ok := parsePmsetBatt(c.out)
		if !ok || got != c.want {
			t.Errorf("%s: got %+v ok=%v, want %+v", c.name, got, ok, c.want)
		}
	}
	if _, ok := parsePmsetBatt(pmsetMini); ok {
		t.Error("a Mac mini read as having a battery")
	}
}

func TestPmsetAdapter(t *testing.T) {
	if w := parsePmsetAdapter(pmsetAdapter); w != 96 {
		t.Fatalf("wattage %d", w)
	}
	if w := parsePmsetAdapter("No adapter attached.\n"); w != 0 {
		t.Fatalf("no adapter read as %dW", w)
	}
}

func TestIoregCapacityBothShapes(t *testing.T) {
	if got := parseIoreg(ioregAppleSilicon); got != (ioregBattery{cycles: 412, capacity: 91}) {
		t.Fatalf("apple silicon: %+v", got)
	}
	if got := parseIoreg(ioregIntel); got != (ioregBattery{cycles: 233, capacity: 88}) {
		t.Fatalf("intel: %+v", got)
	}
}

func TestDarwinStatusFolds(t *testing.T) {
	b, _ := parsePmsetBatt(pmsetCharging)
	cond, cap := parseSPPower(spPower)
	st := darwinStatus(b, 96, parseIoreg(ioregAppleSilicon), cond, cap)
	want := Status{Level: 86, Source: SourceAC, Charging: true, MinutesToFull: 38, Capacity: 91, Cycles: 412, AdapterW: 96, Condition: "Normal"}
	if st != want {
		t.Fatalf("got %+v, want %+v", st, want)
	}
	b, _ = parsePmsetBatt(pmsetOnBattery)
	st = darwinStatus(b, 96, ioregBattery{}, "", 0)
	if st.MinutesLeft != 105 || st.AdapterW != 0 {
		t.Fatalf("on battery kept the adapter or lost the estimate: %+v", st)
	}
}
