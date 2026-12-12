// Package chart is the chart an agent draws: the spec the render_chart tool
// takes, the rules that decide whether a spec can be drawn honestly, and the
// arithmetic (scales, ticks, number formats) the clients must agree on.
//
// The spec is small on purpose. It borrows its vocabulary from the grammar
// most models already know (a mark type, an x and a y channel naming fields in
// flat rows, an optional series field), so a model writes it right the first
// time, and it stops there: no transforms, no layers, no second axis. Anything
// the renderer cannot draw well is refused here with a sentence saying what to
// change, because the tool's answer goes straight back to the model and an
// error it can act on costs one retry while a chart drawn wrong costs a reader.
//
// The rules are shared by three renderers (the web's SVG, the desktop's GPUI
// canvas and Telegram's text table), so the derived numbers live here too and
// testdata/fixtures pins them: Go checks its own answers against the fixtures,
// and the web and desktop tests check theirs against the same files, which is
// what stops the three from drifting apart.
package chart

import (
	"encoding/json"
	"fmt"
	"math"
	"sort"
	"strconv"
	"strings"
)

// Chart types.
const (
	Bar     = "bar"
	Line    = "line"
	Area    = "area"
	Scatter = "scatter"
	Pie     = "pie"
)

// Field types, in the familiar grammar's words.
const (
	Nominal      = "nominal"
	Ordinal      = "ordinal"
	Quantitative = "quantitative"
	Temporal     = "temporal"
)

// Limits. Each one is a property of what a reader can take in, not of what a
// renderer can draw.
const (
	// MaxRows bounds the data a single tool call carries. Past a few hundred
	// points a chart is a texture, and the input is replayed into every later
	// turn's context, so a big spec is paid for again and again.
	MaxRows = 500
	// MaxSeries is the palette's length. A ninth series is never a generated
	// hue: it is indistinguishable from one of the eight for somebody, so it
	// folds into "Other".
	MaxSeries = 8
	// MaxScatterSeries is how many hues stay apart when EVERY pair can meet,
	// which is what points scattered over one plane do. Validated: the first
	// four slots pass all-pairs in both themes, the fifth does not.
	MaxScatterSeries = 4
	// MaxSlices is how many parts a pie can show with each slice distinct from
	// both neighbours, the last one included, since a ring has no end.
	MaxSlices = 5
	// MaxCategories bounds a bar chart's x. Past it every bar is a hairline and
	// every label is unreadable; a table says the same thing better.
	MaxCategories = 50
	// MaxTitle keeps the title a title.
	MaxTitle = 120
)

// Axis is one positional channel.
type Axis struct {
	Field string `json:"field"`
	Type  string `json:"type,omitempty"`
	Label string `json:"label,omitempty"`
	Unit  string `json:"unit,omitempty"`
}

// SeriesSpec names the field that splits rows into series.
type SeriesSpec struct {
	Field string `json:"field"`
	Label string `json:"label,omitempty"`
}

// Spec is a validated chart.
type Spec struct {
	Type   string           `json:"type"`
	Title  string           `json:"title"`
	X      Axis             `json:"x"`
	Y      Axis             `json:"y"`
	Series *SeriesSpec      `json:"series,omitempty"`
	Stack  bool             `json:"stack,omitempty"`
	Rows   []map[string]any `json:"rows"`
}

// Errors is every reason a spec was refused, worded for the model that wrote
// it. All of them at once, not the first: a model that fixes one mistake per
// retry spends a turn per mistake.
type Errors []string

func (e Errors) Error() string { return strings.Join(e, "\n") }

const maxErrors = 12

var topKeys = map[string]bool{"type": true, "title": true, "x": true, "y": true, "series": true, "stack": true, "rows": true}
var axisKeys = map[string]bool{"field": true, "type": true, "label": true, "unit": true}
var seriesKeys = map[string]bool{"field": true, "label": true}

// Validate parses and checks a spec. On success the spec comes back with x's
// type resolved (see resolveXType), so every renderer reads the same answer
// rather than repeating the inference.
func Validate(raw json.RawMessage) (*Spec, error) {
	var errs Errors
	add := func(format string, a ...any) {
		if len(errs) < maxErrors {
			errs = append(errs, fmt.Sprintf(format, a...))
		}
	}

	var top map[string]json.RawMessage
	if err := json.Unmarshal(raw, &top); err != nil || top == nil {
		return nil, Errors{"the input must be a JSON object: {type, title, x, y, rows}"}
	}
	for _, k := range sortedKeys(top) {
		if !topKeys[k] {
			switch k {
			case "data", "values", "points", "dataset":
				add("unknown field %q: the data goes in \"rows\", an array of flat objects", k)
			case "color":
				add("unknown field \"color\": split rows into series with \"series\": {\"field\": ...}; colours are chosen for you")
			default:
				add("unknown field %q; the fields are type, title, x, y, series, stack, rows", k)
			}
		}
	}

	var s Spec
	str := func(key string, dst *string) {
		if v, ok := top[key]; ok {
			if err := json.Unmarshal(v, dst); err != nil {
				add("%q must be a string", key)
			}
		}
	}
	str("type", &s.Type)
	str("title", &s.Title)
	switch s.Type {
	case Bar, Line, Area, Scatter, Pie:
	case "":
		add("\"type\" is required: one of bar, line, area, scatter, pie")
	case "column", "histogram":
		add("\"type\" %q is not supported: use \"bar\"", s.Type)
	case "donut", "doughnut":
		add("\"type\" %q is not supported: use \"pie\"", s.Type)
	default:
		add("\"type\" %q is not supported: use one of bar, line, area, scatter, pie", s.Type)
	}
	s.Title = strings.TrimSpace(s.Title)
	if s.Title == "" {
		add("\"title\" is required: say in a few words what the chart shows")
	} else if len([]rune(s.Title)) > MaxTitle {
		add("\"title\" is %d characters; keep it under %d and put detail in your reply", len([]rune(s.Title)), MaxTitle)
	}

	axis := func(key string, dst *Axis) bool {
		v, ok := top[key]
		if !ok {
			add("%q is required: {\"field\": \"<key in each row>\"}", key)
			return false
		}
		var m map[string]json.RawMessage
		if err := json.Unmarshal(v, &m); err != nil || m == nil {
			add("%q must be an object like {\"field\": \"month\"}", key)
			return false
		}
		for _, k := range sortedKeys(m) {
			if !axisKeys[k] {
				add("unknown field %s.%s; an axis has field, type, label, unit", key, k)
			}
		}
		if err := json.Unmarshal(v, dst); err != nil {
			add("%q: field, type, label and unit must be strings", key)
			return false
		}
		if dst.Field == "" {
			add("%s.field is required: the key in each row holding this value", key)
			return false
		}
		switch dst.Type {
		case "", Nominal, Ordinal, Quantitative, Temporal:
		default:
			add("%s.type %q is not one of nominal, ordinal, quantitative, temporal", key, dst.Type)
			dst.Type = ""
		}
		return true
	}
	xOK := axis("x", &s.X)
	yOK := axis("y", &s.Y)
	if yOK && s.Y.Type != "" && s.Y.Type != Quantitative {
		add("y must be quantitative (a number); put categories on x or in series")
	}
	if yOK {
		s.Y.Type = Quantitative
	}

	if v, ok := top["series"]; ok && string(v) != "null" {
		var m map[string]json.RawMessage
		if err := json.Unmarshal(v, &m); err != nil || m == nil {
			add("\"series\" must be an object like {\"field\": \"region\"}")
		} else {
			for _, k := range sortedKeys(m) {
				if !seriesKeys[k] {
					add("unknown field series.%s; series has field and label", k)
				}
			}
			var ss SeriesSpec
			if err := json.Unmarshal(v, &ss); err != nil || ss.Field == "" {
				add("series.field is required: the key in each row naming its series")
			} else {
				s.Series = &ss
			}
		}
	}
	if v, ok := top["stack"]; ok {
		if err := json.Unmarshal(v, &s.Stack); err != nil {
			add("\"stack\" must be true or false")
		}
	}
	if s.Type == Pie && s.Series != nil {
		add("a pie has no series: x names the slices and y their sizes")
	}
	if s.Stack {
		switch {
		case s.Type != Bar && s.Type != Area:
			add("\"stack\" applies to bar and area charts only")
		case s.Series == nil:
			add("\"stack\" needs a series to stack: add \"series\": {\"field\": ...}")
		}
	}

	rows, ok := top["rows"]
	if !ok {
		add("\"rows\" is required: an array of flat objects, one per data point")
		return nil, errs
	}
	if err := json.Unmarshal(rows, &s.Rows); err != nil {
		add("\"rows\" must be an array of flat objects like {\"month\": \"Jan\", \"sales\": 12}")
		return nil, errs
	}
	switch {
	case len(s.Rows) == 0:
		add("\"rows\" is empty: there is nothing to draw")
	case len(s.Rows) > MaxRows:
		add("\"rows\" has %d entries; the limit is %d. Aggregate first (by day, week or bucket)", len(s.Rows), MaxRows)
	}
	if len(errs) > 0 || !xOK || !yOK {
		return nil, errs
	}

	s.X.Type = resolveXType(&s)
	checkRows(&s, add)
	if len(errs) > 0 {
		return nil, errs
	}
	return &s, nil
}

// resolveXType decides what x is when the spec does not say.
//
// A bar's x is a set of categories whatever its values look like: years on a
// bar chart are labels, not a continuous axis. A scatter's is a measure. A
// line or area reads numbers as numbers, ISO dates as time, and anything else
// as ordered categories in the order the rows give them. Stated once, here,
// and returned in the spec, so no renderer has to guess the same way.
func resolveXType(s *Spec) string {
	if s.X.Type != "" {
		return s.X.Type
	}
	switch s.Type {
	case Bar, Pie:
		return Nominal
	case Scatter:
		return Quantitative
	}
	allNum, allTime := true, true
	for _, r := range s.Rows {
		switch v := r[s.X.Field].(type) {
		case float64:
			allTime = false
		case string:
			allNum = false
			if _, ok := ParseTime(v); !ok {
				allTime = false
			}
		default:
			allNum, allTime = false, false
		}
	}
	switch {
	case allNum:
		return Quantitative
	case allTime:
		return Temporal
	}
	return Ordinal
}

func checkRows(s *Spec, add func(string, ...any)) {
	xf, yf := s.X.Field, s.Y.Field
	seen := map[string]int{}
	series := map[string]bool{}
	cats := map[string]bool{}
	for i, r := range s.Rows {
		if r == nil {
			add("rows[%d] is not an object", i)
			continue
		}
		xv, ok := r[xf]
		if !ok || xv == nil {
			add("rows[%d] has no %q (x.field); every row needs one", i, xf)
			continue
		}
		yv, ok := r[yf].(float64)
		if !ok {
			if _, has := r[yf]; !has {
				add("rows[%d] has no %q (y.field); every row needs a number there", i, yf)
			} else {
				add("rows[%d].%s must be a number, not %s", i, yf, describe(r[yf]))
			}
			continue
		}
		if math.IsNaN(yv) || math.IsInf(yv, 0) {
			add("rows[%d].%s must be a finite number", i, yf)
		}
		if s.Type == Pie && yv < 0 {
			add("rows[%d].%s is negative; a pie's slices are parts of a whole and cannot be", i, yf)
		}
		if s.Stack && yv < 0 {
			add("rows[%d].%s is negative; stacked charts need values of zero or more", i, yf)
		}
		switch s.X.Type {
		case Quantitative:
			if _, ok := xv.(float64); !ok {
				add("rows[%d].%s must be a number because x is quantitative, not %s", i, xf, describe(xv))
				continue
			}
		case Temporal:
			if _, ok := TimeOf(xv); !ok {
				add("rows[%d].%s is not a date: use ISO 8601 like \"2026-03-01\" or \"2026-03-01T14:00:00Z\"", i, xf)
				continue
			}
		default:
			switch xv.(type) {
			case string, float64, bool:
			default:
				add("rows[%d].%s must be a string or number, not %s", i, xf, describe(xv))
				continue
			}
		}
		sk := ""
		if s.Series != nil {
			sv, ok := r[s.Series.Field]
			switch sv.(type) {
			case string, float64, bool:
			default:
				if !ok || sv == nil {
					add("rows[%d] has no %q (series.field)", i, s.Series.Field)
				} else {
					add("rows[%d].%s must be a string or number, not %s", i, s.Series.Field, describe(sv))
				}
				continue
			}
			sk = Key(sv)
			series[sk] = true
		}
		xk := Key(xv)
		cats[xk] = true
		if s.Type != Scatter {
			k := xk + "\x00" + sk
			if j, dup := seen[k]; dup {
				if s.Series != nil {
					add("rows[%d] and rows[%d] both have %s=%s in series %s; give each x one value per series (sum them first)", j, i, xf, xk, sk)
				} else {
					add("rows[%d] and rows[%d] both have %s=%s; give each x one value (sum them first, or add a series)", j, i, xf, xk)
				}
			} else {
				seen[k] = i
			}
		}
	}
	switch {
	case s.Type == Scatter && len(series) > MaxScatterSeries:
		add("%d series on a scatter is too many to tell apart; keep %d at most (fold the rest into \"Other\") or draw one chart per group", len(series), MaxScatterSeries)
	case len(series) > MaxSeries:
		add("%d series is too many to tell apart; keep %d at most and fold the rest into \"Other\"", len(series), MaxSeries)
	}
	if s.Type == Pie && len(cats) > MaxSlices {
		add("a pie of %d slices cannot be read; keep %d at most (fold the smallest into \"Other\") or use a bar chart", len(cats), MaxSlices)
	}
	if s.Type == Pie {
		sum := 0.0
		for _, r := range s.Rows {
			if v, ok := r[yf].(float64); ok {
				sum += v
			}
		}
		if sum <= 0 {
			add("every slice is zero; there is no whole to divide")
		}
	}
	if s.Type == Bar && len(cats) > MaxCategories {
		add("%d bars is too many to read; keep %d at most, or use a line for a long series", len(cats), MaxCategories)
	}
}

// Key is the string a value is grouped and labelled by. A number prints the
// shortest way that round-trips, so 2024 is "2024" and not "2024.000000".
func Key(v any) string {
	switch t := v.(type) {
	case string:
		return t
	case float64:
		return strconv.FormatFloat(t, 'f', -1, 64)
	case bool:
		return strconv.FormatBool(t)
	}
	return ""
}

func describe(v any) string {
	switch v.(type) {
	case nil:
		return "null"
	case string:
		return "a string"
	case float64:
		return "a number"
	case bool:
		return "a boolean"
	case []any:
		return "an array"
	case map[string]any:
		return "an object"
	}
	return "an unknown value"
}

func sortedKeys(m map[string]json.RawMessage) []string {
	ks := make([]string, 0, len(m))
	for k := range m {
		ks = append(ks, k)
	}
	sort.Strings(ks)
	return ks
}
