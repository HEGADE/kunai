package chart

import (
	"fmt"
	"strings"
)

// Markdown writes a chart as its title and a table, for a surface that cannot
// draw one (Telegram). A table is the honest fallback rather than a lesser one:
// it is the "table view" every chart owes its readers anyway, and every value
// the picture shows is in it. Long data is cut at maxRows with the count of
// what was left out, since a chat message is not where a reader scrolls
// through five hundred rows; the picture is one tap away in kunai.
func Markdown(s *Spec, maxRows int) string {
	m := Derive(s)
	series := m.Series
	if len(series) == 0 {
		series = []string{""}
	}
	var b strings.Builder
	b.WriteString("**" + cell(s.Title) + "**\n\n")

	if s.Type == Scatter {
		// A scatter's rows are points, not x positions, so list them as given.
		head := []string{AxisTitle(s.X), AxisTitle(s.Y)}
		if s.Series != nil {
			head = append([]string{s.Series.Field}, head...)
		}
		writeHead(&b, head)
		for i, r := range s.Rows {
			if i == maxRows {
				break
			}
			row := []string{FormatValue(r[s.X.Field].(float64), s.X.Unit), FormatValue(r[s.Y.Field].(float64), s.Y.Unit)}
			if s.Series != nil {
				row = append([]string{Key(r[s.Series.Field])}, row...)
			}
			writeRow(&b, row)
		}
		return more(&b, len(s.Rows), maxRows)
	}

	// Every other type is one row per x, one column per series.
	order := m.Categories
	if order == nil {
		order = categories(s)
	}
	vals := map[string]map[string]float64{}
	total := 0.0
	for _, r := range s.Rows {
		xk := Key(r[s.X.Field])
		sk := ""
		if s.Series != nil {
			sk = Key(r[s.Series.Field])
		}
		if vals[xk] == nil {
			vals[xk] = map[string]float64{}
		}
		v := r[s.Y.Field].(float64)
		vals[xk][sk] = v
		total += v
	}
	head := []string{s.X.Label}
	if head[0] == "" {
		head[0] = s.X.Field
	}
	for _, sk := range series {
		if sk == "" {
			sk = AxisTitle(s.Y)
		}
		head = append(head, sk)
	}
	if s.Type == Pie {
		head = append(head, "Share")
	}
	writeHead(&b, head)
	for i, xk := range order {
		if i == maxRows {
			break
		}
		row := []string{xk}
		for _, sk := range series {
			if v, ok := vals[xk][sk]; ok {
				row = append(row, FormatValue(v, s.Y.Unit))
			} else {
				row = append(row, "")
			}
		}
		if s.Type == Pie && total > 0 {
			row = append(row, fmt.Sprintf("%.0f%%", vals[xk][""]/total*100))
		}
		writeRow(&b, row)
	}
	return more(&b, len(order), maxRows)
}

func writeHead(b *strings.Builder, head []string) {
	writeRow(b, head)
	b.WriteString("|")
	for i := range head {
		if i == 0 {
			b.WriteString(" --- |")
		} else {
			b.WriteString(" ---: |")
		}
	}
	b.WriteString("\n")
}

func writeRow(b *strings.Builder, cells []string) {
	b.WriteString("|")
	for _, c := range cells {
		b.WriteString(" " + cell(c) + " |")
	}
	b.WriteString("\n")
}

func more(b *strings.Builder, n, max int) string {
	if n > max {
		fmt.Fprintf(b, "\n…and %d more rows. The chart is in kunai.\n", n-max)
	}
	return strings.TrimRight(b.String(), "\n")
}

// cell keeps a value on one line and out of the table's own syntax.
func cell(s string) string {
	s = strings.ReplaceAll(s, "\n", " ")
	return strings.ReplaceAll(s, "|", `\|`)
}
