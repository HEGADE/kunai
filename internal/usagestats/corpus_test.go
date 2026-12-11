package usagestats

import (
	"os"
	"path/filepath"
	"testing"
	"time"
)

// TestRealCorpus measures a cold and a warm scan over this machine's own
// transcripts. It reads nothing but local files and writes only to a temp dir,
// and it runs only when asked:
//
//	KUNAI_CORPUS=1 go test ./internal/usagestats/ -run TestRealCorpus -v
func TestRealCorpus(t *testing.T) {
	if os.Getenv("KUNAI_CORPUS") == "" {
		t.Skip("set KUNAI_CORPUS=1 to scan this machine's transcripts")
	}
	home, _ := os.UserHomeDir()
	roots := []Root{{Name: "default", Dir: filepath.Join(home, ".claude", "projects")}}
	accts, _ := filepath.Glob(filepath.Join(home, ".kunai", "accounts", "*", "projects"))
	for _, a := range accts {
		roots = append(roots, Root{Name: filepath.Base(filepath.Dir(a)), Dir: a})
	}
	dir := t.TempDir()
	c := New(dir, func() []Root { return roots })

	start := time.Now()
	c.Refresh()
	cold := time.Since(start)
	st := c.LastScan()
	t.Logf("cold: %v, read %.0f MB over %d files, index %d bytes", cold, float64(st.Read)/1e6, st.Files, st.IndexBytes)

	for i := 0; i < 3; i++ {
		start = time.Now()
		c.Refresh()
		st = c.LastScan()
		t.Logf("warm: %v, read %d bytes", time.Since(start), st.Read)
	}
	info, _ := os.Stat(filepath.Join(dir, "usage-index.json"))
	if info != nil {
		t.Logf("index on disk: %d bytes", info.Size())
	}

	// A restart: a fresh collector over the saved index.
	c2 := New(dir, func() []Root { return roots })
	start = time.Now()
	c2.Refresh()
	t.Logf("warm after reload: %v, read %d bytes", time.Since(start), c2.LastScan().Read)

	rep, _ := c.Report()
	total := 0.0
	for _, m := range rep.Models {
		total += m.Cost
	}
	t.Logf("all-time cost: $%.2f over %d models", total, len(rep.Models))

	if os.Getenv("KUNAI_CORPUS_XRAY") != "" {
		x := c.XRay(XRayQuery{Days: 30})
		t.Logf("x-ray 30d: spend $%.2f, sessions %d, findings %d", x.Spend, x.Sessions, len(x.Findings))
		for i, f := range x.Findings {
			if i >= 10 {
				break
			}
			t.Logf("  $%8.2f  %-10s %s | %s | %s", f.Dollars, f.Kind, f.Title, f.Evidence, f.Fix)
		}
	}
}

func TestRealCorpusProjects(t *testing.T) {
	if os.Getenv("KUNAI_CORPUS") == "" {
		t.Skip()
	}
	home, _ := os.UserHomeDir()
	roots := []Root{{Name: "default", Dir: filepath.Join(home, ".claude", "projects")}}
	accts, _ := filepath.Glob(filepath.Join(home, ".kunai", "accounts", "*", "projects"))
	for _, a := range accts {
		roots = append(roots, Root{Name: filepath.Base(filepath.Dir(a)), Dir: a})
	}
	c := New(t.TempDir(), func() []Root { return roots })
	c.Refresh()
	x := c.XRay(XRayQuery{Days: 30})
	for _, p := range x.ByProject {
		t.Logf("proj %-30s $%8.2f %d", p.Name, p.Cost, p.Sessions)
	}
	for _, p := range x.ByKind {
		t.Logf("kind %-30s $%8.2f %d", p.Name, p.Cost, p.Sessions)
	}
	for _, p := range x.ByTool {
		t.Logf("tool %-30s %d calls carried $%.2f tok %d", p.Name, p.Calls, p.Carried, p.Tokens)
	}
	t.Logf("spend %.2f fresh %.2f write %.2f read %.2f out %.2f carried %.2f agents %.2f", x.Spend, x.Fresh, x.Write, x.Read, x.Output, x.Carried, x.Agents)
	for _, s := range x.Top[:5] {
		t.Logf("%+v", s)
	}
}
