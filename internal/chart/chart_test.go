package chart

import (
	"encoding/json"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

// -update rewrites each valid fixture's "model" from Derive. Review the diff:
// the fixtures are the contract the web and desktop renderers are tested
// against, so a changed model is a changed contract.
var update = flag.Bool("update", false, "rewrite fixture models from Derive")

type fixture struct {
	Name   string          `json:"name"`
	Spec   json.RawMessage `json:"spec"`
	Valid  bool            `json:"valid"`
	Errors []string        `json:"errors,omitempty"`
	Model  *Model          `json:"model,omitempty"`
}

func TestFixtures(t *testing.T) {
	files, _ := filepath.Glob("testdata/fixtures/*.json")
	if len(files) < 10 {
		t.Fatalf("only %d fixtures found", len(files))
	}
	for _, f := range files {
		t.Run(filepath.Base(f), func(t *testing.T) {
			b, err := os.ReadFile(f)
			if err != nil {
				t.Fatal(err)
			}
			var fx fixture
			if err := json.Unmarshal(b, &fx); err != nil {
				t.Fatal(err)
			}
			s, err := Validate(fx.Spec)
			if !fx.Valid {
				if err == nil {
					t.Fatalf("%s: accepted, want refused", fx.Name)
				}
				for _, want := range fx.Errors {
					if !strings.Contains(err.Error(), want) {
						t.Errorf("%s: errors %q lack %q", fx.Name, err.Error(), want)
					}
				}
				return
			}
			if err != nil {
				t.Fatalf("%s: refused: %v", fx.Name, err)
			}
			m := Derive(s)
			if *update {
				fx.Model = &m
				out, _ := json.MarshalIndent(fx, "", "  ")
				if err := os.WriteFile(f, append(out, '\n'), 0o644); err != nil {
					t.Fatal(err)
				}
				return
			}
			if fx.Model == nil {
				t.Fatalf("%s: no model; run go test ./internal/chart -update and review", fx.Name)
			}
			if !reflect.DeepEqual(*fx.Model, m) {
				got, _ := json.Marshal(m)
				want, _ := json.Marshal(fx.Model)
				t.Errorf("%s:\n got  %s\n want %s", fx.Name, got, want)
			}
		})
	}
}

func TestFormat(t *testing.T) {
	b, err := os.ReadFile("testdata/format.json")
	if err != nil {
		t.Fatal(err)
	}
	var fx struct {
		Values []struct {
			V    float64 `json:"v"`
			Unit string  `json:"unit"`
			Want string  `json:"want"`
		} `json:"values"`
		Scales []struct {
			Lo, Hi float64
			Zero   bool
			Unit   string
			Domain []float64
			Ticks  []string
		} `json:"scales"`
		Times []struct {
			S    string   `json:"s"`
			Want *float64 `json:"want"`
		} `json:"times"`
	}
	if err := json.Unmarshal(b, &fx); err != nil {
		t.Fatal(err)
	}
	for _, c := range fx.Values {
		if got := FormatValue(c.V, c.Unit); got != c.Want {
			t.Errorf("FormatValue(%v, %q) = %q, want %q", c.V, c.Unit, got, c.Want)
		}
	}
	for _, c := range fx.Scales {
		sc := NiceScale(c.Lo, c.Hi, c.Zero)
		got := TickLabels(sc, c.Unit)
		if sc.Lo != c.Domain[0] || sc.Hi != c.Domain[1] || !reflect.DeepEqual(got, c.Ticks) {
			t.Errorf("NiceScale(%v, %v, %v) = [%v, %v] %q, want %v %q", c.Lo, c.Hi, c.Zero, sc.Lo, sc.Hi, got, c.Domain, c.Ticks)
		}
	}
	for _, c := range fx.Times {
		got, ok := ParseTime(c.S)
		switch {
		case c.Want == nil && ok:
			t.Errorf("ParseTime(%q) = %v, want refused", c.S, got)
		case c.Want != nil && (!ok || got != *c.Want):
			t.Errorf("ParseTime(%q) = %v %v, want %v", c.S, got, ok, *c.Want)
		}
	}
}

func TestRowCap(t *testing.T) {
	rows := make([]string, MaxRows+1)
	for i := range rows {
		rows[i] = fmt.Sprintf(`{"x": %d, "y": 1}`, i)
	}
	spec := `{"type":"line","title":"T","x":{"field":"x"},"y":{"field":"y"},"rows":[` + strings.Join(rows, ",") + `]}`
	_, err := Validate(json.RawMessage(spec))
	if err == nil || !strings.Contains(err.Error(), "the limit is 500") {
		t.Fatalf("501 rows: %v", err)
	}
}

func TestCallAnswers(t *testing.T) {
	text, isErr := Call(json.RawMessage(`{"type":"bar","title":"T","x":{"field":"a"},"y":{"field":"b"},"rows":[{"a":"x","b":1}]}`))
	if isErr || !strings.HasPrefix(text, "rendered") {
		t.Fatalf("good spec: %v %q", isErr, text)
	}
	text, isErr = Call(json.RawMessage(`{"type":"bar"}`))
	if !isErr || !strings.Contains(text, "title") || !strings.Contains(text, "call render_chart again") {
		t.Fatalf("bad spec: %v %q", isErr, text)
	}
}

func TestSchemaIsJSON(t *testing.T) {
	var v map[string]any
	if err := json.Unmarshal(Schema(), &v); err != nil || v["type"] != "object" {
		t.Fatalf("schema: %v %v", err, v)
	}
}

func TestWithPrompt(t *testing.T) {
	if WithPrompt("") != PromptLine {
		t.Fatal("empty other should be the chart line alone")
	}
	got := WithPrompt("You are in a worktree.")
	if !strings.HasPrefix(got, PromptLine) || !strings.HasSuffix(got, "You are in a worktree.") {
		t.Fatalf("composed: %q", got)
	}
}
