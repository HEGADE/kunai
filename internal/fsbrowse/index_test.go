package fsbrowse

import (
	"context"
	"os"
	"path/filepath"
	"sort"
	"sync"
	"testing"
	"time"
)

func mkdirs(t *testing.T, root string, rels ...string) {
	t.Helper()
	for _, r := range rels {
		if err := os.MkdirAll(filepath.Join(root, r), 0o755); err != nil {
			t.Fatal(err)
		}
	}
}

func walkAll(t *testing.T, root string, opt IndexOptions) ([]Folder, bool) {
	t.Helper()
	var got []Folder
	complete := Walk(context.Background(), root, opt, func(f Folder) { got = append(got, f) })
	return got, complete
}

func names(fs []Folder, root string) []string {
	out := make([]string, 0, len(fs))
	for _, f := range fs {
		rel, _ := filepath.Rel(root, f.Path)
		out = append(out, rel)
	}
	sort.Strings(out)
	return out
}

// The index is for finding the folders somebody would name. Dependencies,
// build output and dotfolders are large, are never where a session starts,
// and would crowd the real folders out of a capped walk, so they are neither
// listed nor walked into.
func TestWalkSkipsWhatIsNeverAProject(t *testing.T) {
	root := t.TempDir()
	mkdirs(t, root,
		"coding/app/src",
		"coding/app/node_modules/left-pad",
		"coding/app/target/debug",
		"coding/app/target-astra/debug",
		"coding/app/vendor/x",
		"coding/app/dist",
		"coding/app/build",
		"coding/app/__pycache__",
		".cache/thing",
		"notes",
	)
	if err := os.WriteFile(filepath.Join(root, "notes", "file.txt"), []byte("x"), 0o644); err != nil {
		t.Fatal(err)
	}
	got, complete := walkAll(t, root, DefaultIndexOptions)
	if !complete {
		t.Fatal("a small tree should be walked to the end")
	}
	want := []string{"coding", "coding/app", "coding/app/src", "notes"}
	if g := names(got, root); !equal(g, want) {
		t.Fatalf("folders = %v, want %v", g, want)
	}
}

// Depth and count both bound the walk, and it goes nearest first, so the
// cap cuts the deep folders and keeps the shallow ones.
func TestWalkIsBoundedAndNearestFirst(t *testing.T) {
	root := t.TempDir()
	mkdirs(t, root, "a/b/c/d/e", "z")
	got, _ := walkAll(t, root, IndexOptions{MaxDepth: 3, MaxFolders: 100})
	if g, want := names(got, root), []string{"a", "a/b", "a/b/c", "z"}; !equal(g, want) {
		t.Fatalf("depth 3: %v, want %v", g, want)
	}
	got, complete := walkAll(t, root, IndexOptions{MaxDepth: 10, MaxFolders: 2})
	if complete {
		t.Error("a walk stopped by the cap reported itself complete")
	}
	if g, want := names(got, root), []string{"a", "z"}; !equal(g, want) {
		t.Fatalf("cap 2: %v, want the two nearest %v", g, want)
	}
}

// A checkout says so, with its branch and when it was last worked in, and a
// worktree (whose .git is a file) counts as one too.
func TestWalkMarksRepositories(t *testing.T) {
	root := t.TempDir()
	mkdirs(t, root, "kunai/.git", "plain", "wt", "gitdirs/wtmeta")
	if err := os.WriteFile(filepath.Join(root, "kunai/.git/HEAD"), []byte("ref: refs/heads/nightly\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(root, "kunai/.git/index"), []byte("x"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(root, "wt/.git"), []byte("gitdir: ../gitdirs/wtmeta\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(root, "gitdirs/wtmeta/HEAD"), []byte("ref: refs/heads/feature\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	got, _ := walkAll(t, root, DefaultIndexOptions)
	by := map[string]Folder{}
	for _, f := range got {
		by[f.Name] = f
	}
	if k := by["kunai"]; !k.Repo || k.Branch != "nightly" || k.Touched == 0 {
		t.Errorf("kunai = %+v, want a repo on nightly with a touched time", k)
	}
	if w := by["wt"]; !w.Repo || w.Branch != "feature" || w.Touched == 0 {
		t.Errorf("worktree = %+v, want a repo on feature", w)
	}
	if p := by["plain"]; p.Repo || p.Branch != "" {
		t.Errorf("plain = %+v, want no repo", p)
	}
}

// A symlink is not followed, so a link back up the tree cannot loop the walk.
func TestWalkDoesNotFollowSymlinks(t *testing.T) {
	root := t.TempDir()
	mkdirs(t, root, "a")
	if err := os.Symlink(root, filepath.Join(root, "a", "loop")); err != nil {
		t.Skipf("symlinks unavailable: %v", err)
	}
	got, complete := walkAll(t, root, IndexOptions{MaxDepth: 10, MaxFolders: 100})
	if !complete || len(got) != 1 {
		t.Fatalf("got %v (complete %v), want just a", names(got, root), complete)
	}
}

// The cache keeps a walk for its TTL, then answers with the stale one at once
// while a new walk runs behind it, rather than making somebody wait.
func TestIndexCacheKeepsAWalkForItsTTL(t *testing.T) {
	root := t.TempDir()
	mkdirs(t, root, "a")
	c := NewIndexCache(root, DefaultIndexOptions, time.Minute)
	clock := time.Unix(1_000_000, 0)
	var mu sync.Mutex
	c.now = func() time.Time { mu.Lock(); defer mu.Unlock(); return clock }
	advance := func(d time.Duration) { mu.Lock(); clock = clock.Add(d); mu.Unlock() }
	walks := 0
	var wmu sync.Mutex
	c.walk = func(ctx context.Context, r string, o IndexOptions, emit func(Folder)) bool {
		wmu.Lock()
		walks++
		wmu.Unlock()
		return Walk(ctx, r, o, emit)
	}
	count := func() int { wmu.Lock(); defer wmu.Unlock(); return walks }

	first := c.Get(5 * time.Second)
	if first.Partial || len(first.Folders) != 1 || first.Home != root {
		t.Fatalf("first = %+v, want the complete walk", first)
	}
	advance(30 * time.Second)
	if again := c.Get(0); again != first || count() != 1 {
		t.Fatalf("inside the TTL it walked again (%d walks)", count())
	}
	mkdirs(t, root, "b")
	advance(time.Minute)
	stale := c.Get(0)
	if stale != first {
		t.Fatal("a stale index should be answered at once, not waited on")
	}
	deadline := time.Now().Add(5 * time.Second)
	for {
		if got := c.Get(0); got != first {
			if len(got.Folders) != 2 {
				t.Fatalf("rebuilt index has %d folders, want 2", len(got.Folders))
			}
			break
		}
		if time.Now().After(deadline) {
			t.Fatal("the stale index was never rebuilt")
		}
		time.Sleep(5 * time.Millisecond)
	}
	if count() != 2 {
		t.Fatalf("%d walks, want 2", count())
	}
}

// A cold walk that runs long is never waited on past the caller's limit:
// the answer is what it has found so far, marked partial, and a second
// request does not start a second walk.
func TestIndexCacheAnswersAColdSlowWalkPartially(t *testing.T) {
	c := NewIndexCache(t.TempDir(), DefaultIndexOptions, time.Minute)
	release := make(chan struct{})
	started := 0
	var mu sync.Mutex
	c.walk = func(ctx context.Context, r string, o IndexOptions, emit func(Folder)) bool {
		mu.Lock()
		started++
		mu.Unlock()
		emit(Folder{Path: "/x/first", Name: "first"})
		<-release
		emit(Folder{Path: "/x/second", Name: "second"})
		return true
	}
	got := c.Get(20 * time.Millisecond)
	if !got.Partial || len(got.Folders) != 1 {
		t.Fatalf("got %+v, want a partial index with the one folder found", got)
	}
	_ = c.Get(10 * time.Millisecond)
	mu.Lock()
	if started != 1 {
		t.Errorf("%d walks started, want 1", started)
	}
	mu.Unlock()
	close(release)
	full := c.Get(5 * time.Second)
	if full.Partial || len(full.Folders) != 2 {
		t.Fatalf("after the walk: %+v, want both folders, complete", full)
	}
}

func equal(a, b []string) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}
