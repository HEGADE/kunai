package chart

// The arithmetic every renderer must do identically: where the axis starts and
// ends, which ticks it carries, and how a number is written. Each function here
// has a twin in web/src/lib/chart/scale.ts and desktop/src/ui/chart/scale.rs;
// testdata/fixtures pins all three to the same answers. Change one, change the
// others and the fixtures in the same commit.

import (
	"math"
	"regexp"
	"strconv"
	"strings"
)

// Scale is a nice domain and the ticks across it.
type Scale struct {
	Lo, Hi, Step float64
	Ticks        []float64
}

// NiceScale extends [lo, hi] outwards to round numbers and lists about five
// ticks across it, at steps of 1, 2, 2.5 or 5 times a power of ten.
// zero forces the domain to include 0, which a bar, an area and a stack need:
// their length IS the value, so a baseline anywhere else lies about it.
func NiceScale(lo, hi float64, zero bool) Scale {
	if zero {
		lo, hi = math.Min(lo, 0), math.Max(hi, 0)
	}
	if lo == hi {
		pad := math.Abs(lo) * 0.1
		if pad == 0 {
			pad = 1
		}
		if lo >= 0 && (zero || lo == 0) {
			lo, hi = 0, hi+pad
		} else {
			lo, hi = lo-pad, hi+pad
		}
	}
	raw := (hi - lo) / 5
	mag := math.Pow(10, math.Floor(math.Log10(raw)))
	// Log10 is not exact at powers of ten on every platform (1000 can come
	// back as 2.9999999999999996), so the magnitude is corrected by hand rather
	// than trusted; the twins do the same so all three agree.
	if mag*10 <= raw {
		mag *= 10
	}
	if mag > raw {
		mag /= 10
	}
	r := raw / mag
	var m float64
	switch {
	case r <= 1:
		m = 1
	case r <= 2:
		m = 2
	case r <= 2.5:
		m = 2.5
	case r <= 5:
		m = 5
	default:
		m = 10
	}
	step := m * mag
	k0 := math.Floor(lo/step + 1e-9)
	k1 := math.Ceil(hi/step - 1e-9)
	sc := Scale{Lo: clean(k0 * step), Hi: clean(k1 * step), Step: step}
	for k := k0; k <= k1+1e-9; k++ {
		sc.Ticks = append(sc.Ticks, clean(k*step))
	}
	return sc
}

// clean drops float noise (0.30000000000000004) by rounding to 12 significant
// digits, which no axis needs more of.
func clean(v float64) float64 {
	c, _ := strconv.ParseFloat(strconv.FormatFloat(v, 'g', 12, 64), 64)
	if c == 0 {
		return 0 // no "-0"
	}
	return c
}

// decimalsFor is how many decimals a multiple of step needs to print exactly.
func decimalsFor(step float64) int {
	for d := 0; d < 6; d++ {
		p := step * math.Pow(10, float64(d))
		if math.Abs(p-math.Round(p)) < 1e-6*math.Max(1, p) {
			return d
		}
	}
	return 6
}

// compactUnit picks K, M or B for an axis whose largest tick reaches 10,000.
// One style per axis: every tick on it uses the same suffix.
func compactUnit(maxAbs float64) (float64, string) {
	switch {
	case maxAbs >= 1e9:
		return 1e9, "B"
	case maxAbs >= 1e6:
		return 1e6, "M"
	case maxAbs >= 1e4:
		return 1e3, "K"
	}
	return 1, ""
}

// TickLabels writes a scale's ticks: in full under 10,000 (0 / 2,500 / 5,000),
// compact on an axis that reaches it (0 / 10K / 20K), with the decimals the
// step needs and no more, and the unit when it belongs on a tick (see
// TickUnit).
func TickLabels(sc Scale, unit string) []string {
	maxAbs := 0.0
	for _, t := range sc.Ticks {
		maxAbs = math.Max(maxAbs, math.Abs(t))
	}
	div, suffix := compactUnit(maxAbs)
	d := decimalsFor(sc.Step / div)
	out := make([]string, len(sc.Ticks))
	for i, t := range sc.Ticks {
		if t == 0 {
			// The baseline is plain 0 whatever the others need: "0K" and
			// "0.0" are noise on the one tick everybody reads at a glance.
			out[i] = TickUnit("0", unit)
			continue
		}
		out[i] = TickUnit(group(fixed(t/div, d))+suffix, unit)
	}
	return out
}

// FormatValue writes one value for a tooltip or a table: grouped, at most two
// decimals (four under 1, where two would round most of it away), trailing
// zeros dropped, compact from a million.
func FormatValue(v float64, unit string) string {
	a := math.Abs(v)
	var s string
	switch {
	case a >= 1e6:
		div, suffix := compactUnit(a)
		s = group(trim(fixed(v/div, 2))) + suffix
	case a >= 1 || a == 0:
		s = group(trim(fixed(v, 2)))
	default:
		s = trim(fixed(v, 4))
	}
	return WithUnit(s, unit)
}

// WithUnit attaches a unit: a currency symbol before the number, a percent
// sign straight after it, anything else after a space.
func WithUnit(s, unit string) string {
	switch {
	case unit == "":
		return s
	case isCurrency(unit):
		if strings.HasPrefix(s, "-") {
			return "-" + unit + s[1:]
		}
		return unit + s
	case unit == "%":
		return s + "%"
	}
	return s + " " + unit
}

// TickUnit is WithUnit for an axis tick, which carries only a currency or a
// percent sign. A unit like "ms" on every tick is noise; it goes in the axis
// title once (see AxisTitle).
func TickUnit(s, unit string) string {
	if isCurrency(unit) || unit == "%" {
		return WithUnit(s, unit)
	}
	return s
}

// AxisTitle is an axis's label with its unit when the ticks do not carry it:
// "Latency (ms)".
func AxisTitle(a Axis) string {
	t := a.Label
	if t == "" {
		t = a.Field
	}
	if a.Unit != "" && !isCurrency(a.Unit) && a.Unit != "%" {
		t += " (" + a.Unit + ")"
	}
	return t
}

func isCurrency(u string) bool {
	switch u {
	case "$", "€", "£", "¥", "₹":
		return true
	}
	return false
}

func fixed(v float64, d int) string {
	s := strconv.FormatFloat(v, 'f', d, 64)
	if strings.Trim(s, "-0.") == "" {
		// -0.00 and friends
		return strings.TrimPrefix(s, "-")
	}
	return s
}

func trim(s string) string {
	if strings.Contains(s, ".") {
		s = strings.TrimRight(strings.TrimRight(s, "0"), ".")
	}
	return s
}

// group puts thousands separators into the integer part.
func group(s string) string {
	neg := strings.HasPrefix(s, "-")
	if neg {
		s = s[1:]
	}
	intPart, frac := s, ""
	if i := strings.IndexByte(s, '.'); i >= 0 {
		intPart, frac = s[:i], s[i:]
	}
	var b strings.Builder
	for i, c := range intPart {
		if i > 0 && (len(intPart)-i)%3 == 0 {
			b.WriteByte(',')
		}
		b.WriteRune(c)
	}
	out := b.String() + frac
	if neg {
		return "-" + out
	}
	return out
}

var timeRe = regexp.MustCompile(`^(\d{4})-(\d{2})(?:-(\d{2})(?:[T ](\d{2}):(\d{2})(?::(\d{2})(?:\.\d+)?)?)?)?(Z|[+-]\d{2}:?\d{2})?$`)

// ParseTime reads the ISO 8601 shapes a model writes (a month, a day, a time
// with or without seconds and zone) into milliseconds since the epoch. A time
// with no zone is read as UTC everywhere, so the three renderers place it
// identically whatever the reader's clock says.
func ParseTime(s string) (float64, bool) {
	m := timeRe.FindStringSubmatch(strings.TrimSpace(s))
	if m == nil {
		return 0, false
	}
	n := func(i, def int) int {
		if m[i] == "" {
			return def
		}
		v, _ := strconv.Atoi(m[i])
		return v
	}
	y, mo, d := n(1, 0), n(2, 1), n(3, 1)
	h, mi, sec := n(4, 0), n(5, 0), n(6, 0)
	if mo < 1 || mo > 12 || d < 1 || d > 31 || h > 23 || mi > 59 || sec > 60 {
		return 0, false
	}
	ms := float64(daysFromCivil(y, mo, d))*86400000 + float64(h*3600+mi*60+sec)*1000
	if z := m[7]; z != "" && z != "Z" {
		sign := 1.0
		if z[0] == '-' {
			sign = -1
		}
		z = strings.ReplaceAll(z[1:], ":", "")
		zh, _ := strconv.Atoi(z[:2])
		zm, _ := strconv.Atoi(z[2:])
		ms -= sign * float64(zh*3600+zm*60) * 1000
	}
	return ms, true
}

// TimeOf reads a temporal x value: an ISO string, or a number already in
// epoch milliseconds.
func TimeOf(v any) (float64, bool) {
	switch t := v.(type) {
	case float64:
		return t, true
	case string:
		return ParseTime(t)
	}
	return 0, false
}

// daysFromCivil counts days since 1970-01-01 for a proleptic Gregorian date
// (the well-known era algorithm), so no time library's local zone is involved.
func daysFromCivil(y, m, d int) int {
	if m <= 2 {
		y--
	}
	era := y
	if y < 0 {
		era = y - 399
	}
	era /= 400
	yoe := y - era*400
	mp := (m + 9) % 12
	doy := (153*mp+2)/5 + d - 1
	doe := yoe*365 + yoe/4 - yoe/100 + doy
	return era*146097 + doe - 719468
}
