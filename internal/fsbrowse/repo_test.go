package fsbrowse

import (
	"os"
	"path/filepath"
	"testing"
)

// A listing says which folders are checkouts and what branch they are on, for
// an ordinary clone, a worktree (whose .git is a file) and a detached head,
// and says nothing about a plain folder.
func TestListMarksRepositories(t *testing.T) {
	root := t.TempDir()
	clone := filepath.Join(root, "clone")
	mustMkdir(t, clone)
	mustMkdir(t, filepath.Join(clone, ".git"))
	writeFile(t, filepath.Join(clone, ".git", "HEAD"), "ref: refs/heads/feature/x\n")

	gitdir := filepath.Join(root, "store")
	mustMkdir(t, gitdir)
	writeFile(t, filepath.Join(gitdir, "HEAD"), "ref: refs/heads/wt\n")
	tree := filepath.Join(root, "tree")
	mustMkdir(t, tree)
	writeFile(t, filepath.Join(tree, ".git"), "gitdir: "+gitdir+"\n")

	detached := filepath.Join(root, "detached")
	mustMkdir(t, detached)
	mustMkdir(t, filepath.Join(detached, ".git"))
	writeFile(t, filepath.Join(detached, ".git", "HEAD"), "0123456789abcdef0123456789abcdef01234567\n")

	mustMkdir(t, filepath.Join(root, "plain"))

	got, err := List(root)
	if err != nil {
		t.Fatal(err)
	}
	type mark struct {
		repo   bool
		branch string
	}
	seen := map[string]mark{}
	for _, e := range got.Entries {
		seen[e.Name] = mark{e.Repo, e.Branch}
	}
	want := map[string]mark{
		"clone":    {true, "feature/x"},
		"tree":     {true, "wt"},
		"detached": {true, ""},
		"plain":    {false, ""},
	}
	for name, w := range want {
		if seen[name] != w {
			t.Errorf("%s: got %+v, want %+v", name, seen[name], w)
		}
	}
}

// On macOS, listing the home folder must not look inside the folders the
// system guards with a consent prompt, nor into any mounted volume.
func TestMayProbeRespectsMacConsent(t *testing.T) {
	cases := []struct {
		goos, home, dir, name string
		want                  bool
	}{
		{"darwin", "/Users/me", "/Users/me", "Documents", false},
		{"darwin", "/Users/me", "/Users/me", "Downloads", false},
		{"darwin", "/Users/me", "/Users/me", "code", true},
		{"darwin", "/Users/me", "/Users/me/Documents", "thing", true},
		{"darwin", "/Users/me", "/Volumes", "USB", false},
		{"linux", "/home/me", "/home/me", "Documents", true},
	}
	for _, c := range cases {
		if got := mayProbe(c.goos, c.home, c.dir, c.name); got != c.want {
			t.Errorf("mayProbe(%q, %q, %q) = %v, want %v", c.goos, c.dir, c.name, got, c.want)
		}
	}
}

func writeFile(t *testing.T, p, s string) {
	t.Helper()
	if err := os.WriteFile(p, []byte(s), 0o644); err != nil {
		t.Fatal(err)
	}
}
