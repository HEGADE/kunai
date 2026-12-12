package chart

import (
	"math"
	"sort"
)

// Model is what a renderer derives from a spec before it draws anything: the
// order of the series and categories and the scales. It is computed here as
// the reference, and the fixtures carry it so the web and desktop renderers
// can be checked against the same answers.
type Model struct {
	XType      string    `json:"xType"`
	Series     []string  `json:"series"`
	Categories []string  `json:"categories,omitempty"`
	YDomain    []float64 `json:"yDomain,omitempty"`
	YTicks     []string  `json:"yTicks,omitempty"`
	XDomain    []float64 `json:"xDomain,omitempty"`
	XTicks     []string  `json:"xTicks,omitempty"`
}

// Categorical reports whether x is drawn as a set of bands or points in a
// fixed order rather than on a continuous axis.
func Categorical(s *Spec) bool {
	if s.Type == Bar || s.Type == Pie {
		return true
	}
	return s.X.Type == Nominal || s.X.Type == Ordinal
}

// Derive computes the model. The spec must have passed Validate.
func Derive(s *Spec) Model {
	m := Model{XType: s.X.Type, Series: []string{}}
	seen := map[string]bool{}
	if s.Series != nil {
		for _, r := range s.Rows {
			k := Key(r[s.Series.Field])
			if !seen[k] {
				seen[k] = true
				m.Series = append(m.Series, k)
			}
		}
	}
	if Categorical(s) {
		m.Categories = categories(s)
	}
	if s.Type == Pie {
		return m
	}

	// y extent: each value, or for a stack each category's total.
	lo, hi := math.Inf(1), math.Inf(-1)
	if s.Stack {
		sums := map[string]float64{}
		for _, r := range s.Rows {
			sums[Key(r[s.X.Field])] += r[s.Y.Field].(float64)
		}
		for _, v := range sums {
			lo, hi = math.Min(lo, v), math.Max(hi, v)
		}
	} else {
		for _, r := range s.Rows {
			v := r[s.Y.Field].(float64)
			lo, hi = math.Min(lo, v), math.Max(hi, v)
		}
	}
	ys := NiceScale(lo, hi, s.Type == Bar || s.Type == Area)
	m.YDomain = []float64{ys.Lo, ys.Hi}
	m.YTicks = TickLabels(ys, s.Y.Unit)

	if s.X.Type == Quantitative && !Categorical(s) {
		xlo, xhi := math.Inf(1), math.Inf(-1)
		for _, r := range s.Rows {
			v := r[s.X.Field].(float64)
			xlo, xhi = math.Min(xlo, v), math.Max(xhi, v)
		}
		xs := NiceScale(xlo, xhi, false)
		m.XDomain = []float64{xs.Lo, xs.Hi}
		m.XTicks = TickLabels(xs, s.X.Unit)
	}
	if s.X.Type == Temporal && !Categorical(s) {
		xlo, xhi := math.Inf(1), math.Inf(-1)
		for _, r := range s.Rows {
			v, _ := TimeOf(r[s.X.Field])
			xlo, xhi = math.Min(xlo, v), math.Max(xhi, v)
		}
		m.XDomain = []float64{xlo, xhi}
	}
	return m
}

// categories lists x's distinct values in drawing order: as the rows give them
// for a nominal or ordinal x (the model chose that order, and a ranked bar
// chart depends on it), ascending for numbers and dates.
func categories(s *Spec) []string {
	type cat struct {
		key string
		n   float64
	}
	var cs []cat
	seen := map[string]bool{}
	for _, r := range s.Rows {
		v := r[s.X.Field]
		k := Key(v)
		if seen[k] {
			continue
		}
		seen[k] = true
		c := cat{key: k}
		switch s.X.Type {
		case Quantitative:
			c.n, _ = v.(float64)
		case Temporal:
			c.n, _ = TimeOf(v)
		}
		cs = append(cs, c)
	}
	if s.X.Type == Quantitative || s.X.Type == Temporal {
		sort.SliceStable(cs, func(i, j int) bool { return cs[i].n < cs[j].n })
	}
	out := make([]string, len(cs))
	for i, c := range cs {
		out[i] = c.key
	}
	return out
}
