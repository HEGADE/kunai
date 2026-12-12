package fsbrowse

import (
	"context"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"time"
)

// The folder index: every folder under the home directory a few levels deep,
// so choosing where a session starts can be a search instead of a walk down
// the tree one listing at a time.
//
// It is the same reach as List, which already lists any directory on request
// (see the package comment): a walk of the home folder names nothing a person
// could not have clicked to. What it adds is only that it is done ahead of
// time, so everything about it is bounded. Folders only, never a file and
// never a file's contents; a few levels deep, a few thousand at most; the
// folders that are somebody's dependencies or build output skipped, because
// they are large, never a place a session starts, and would crowd out the
// folders that are. One walk at a time, kept for a short while, and a request
// never waits on a cold walk for longer than its caller says.

// Folder is one folder the index found.
type Folder struct {
	Path string `json:"path"`
	Name string `json:"name"`
	// Repo marks a git checkout, Branch the branch it is on, and Touched
	// (unix seconds) when its git state last changed, so the picker can offer
	// the codebases somebody actually works in first.
	Repo    bool   `json:"repo,omitempty"`
	Branch  string `json:"branch,omitempty"`
	Touched int64  `json:"touched,omitempty"`
}

// Index is the answer to GET /api/browse/index.
type Index struct {
	// Home is the root the index was built from, so a client can show paths
	// under it as "~" with the machine's own home rather than its own.
	Home    string   `json:"home"`
	Folders []Folder `json:"folders"`
	// Partial is a walk still under way: what it has found so far. Ask again
	// shortly for the rest.
	Partial bool `json:"partial"`
	// Truncated is a walk that stopped at the folder cap.
	Truncated bool      `json:"truncated,omitempty"`
	BuiltAt   time.Time `json:"built_at"`
}

// IndexOptions bounds a walk.
type IndexOptions struct {
	// MaxDepth is how many levels below the root are listed (1 is the root's
	// own children).
	MaxDepth int
	// MaxFolders stops the walk once this many folders are found.
	MaxFolders int
}

// DefaultIndexOptions: four levels reaches ~/coding/org/repo/package, and
// five thousand folders is a few hundred KB of JSON, sent once per dialog.
var DefaultIndexOptions = IndexOptions{MaxDepth: 4, MaxFolders: 5000}

// skipDirs are folders that are never somewhere a session starts: other
// people's code a package manager put there, and build output. Each can hold
// tens of thousands of folders of its own.
var skipDirs = map[string]bool{
	"node_modules": true, "vendor": true, "dist": true, "build": true, "__pycache__": true,
	"venv": true, "site-packages": true, "bower_components": true, "Pods": true, "DerivedData": true,
	"Library": true, "snap": true,
}

// skipName reports whether a folder is left out of the index (and not walked).
// Dotfolders are skipped here, unlike in List: the index is for finding the
// folders somebody would name, and ~/.cache, ~/.npm and ~/.rustup are a large
// share of most home trees and never that. A project in a dotfolder is still
// one path away.
func skipName(name string) bool {
	return strings.HasPrefix(name, ".") || skipDirs[name] || strings.HasPrefix(name, "target")
}

// Walk lists the folders under root breadth-first, nearest first, up to the
// options' depth and count, calling emit for each. It returns whether it
// reached the end (false when the cap or ctx stopped it). Symlinks are not
// followed, so a link back up the tree cannot make it loop, and on macOS the
// consent-protected folders in the home directory are named but never
// entered (see mayProbe), or building an index would put up a prompt about
// Documents nobody asked for.
func Walk(ctx context.Context, root string, opt IndexOptions, emit func(Folder)) bool {
	home, _ := os.UserHomeDir()
	gomod := filepath.Join(home, "go", "pkg")
	type item struct {
		path  string
		depth int
	}
	queue := []item{{root, 0}}
	found := 0
	for len(queue) > 0 {
		if ctx.Err() != nil {
			return false
		}
		it := queue[0]
		queue = queue[1:]
		entries, err := os.ReadDir(it.path)
		if err != nil {
			continue // unreadable: skip it, keep the rest
		}
		for _, e := range entries {
			if !e.IsDir() || skipName(e.Name()) {
				continue
			}
			full := filepath.Join(it.path, e.Name())
			if full == gomod {
				continue // the Go module cache: thousands of other people's packages
			}
			f := Folder{Path: full, Name: e.Name()}
			enter := mayProbe(runtime.GOOS, home, it.path, e.Name())
			if enter {
				f.Repo, f.Branch = repoAt(full)
				if f.Repo {
					f.Touched = touched(full)
				}
			}
			emit(f)
			if found++; opt.MaxFolders > 0 && found >= opt.MaxFolders {
				return false
			}
			if enter && it.depth+1 < opt.MaxDepth {
				queue = append(queue, item{full, it.depth + 1})
			}
		}
	}
	return true
}

// touched is when a checkout's git state last changed: the index file is
// rewritten by every add, commit, checkout and status, so it is the best
// cheap sign of somebody working there. A folder's own mtime is not, since it
// only changes when an entry is added or removed.
func touched(repo string) int64 {
	gitDir := filepath.Join(repo, ".git")
	if info, err := os.Lstat(gitDir); err == nil && !info.IsDir() {
		if b, err := os.ReadFile(gitDir); err == nil {
			if ref, ok := strings.CutPrefix(strings.TrimSpace(string(b)), "gitdir:"); ok {
				gitDir = strings.TrimSpace(ref)
				if !filepath.IsAbs(gitDir) {
					gitDir = filepath.Join(repo, gitDir)
				}
			}
		}
	}
	for _, f := range []string{"index", "HEAD"} {
		if info, err := os.Stat(filepath.Join(gitDir, f)); err == nil {
			return info.ModTime().Unix()
		}
	}
	return 0
}

// IndexCache keeps the last index for a short while and rebuilds it in the
// background, one walk at a time.
type IndexCache struct {
	root string
	opt  IndexOptions
	ttl  time.Duration
	now  func() time.Time
	walk func(ctx context.Context, root string, opt IndexOptions, emit func(Folder)) bool

	mu       sync.Mutex
	done     *Index        // the last complete walk
	building bool          // a walk is under way
	progress []Folder      // what the walk under way has found
	finished chan struct{} // closed when the walk under way ends
}

// NewIndexCache indexes root ("" is the home directory), keeping a walk for ttl.
func NewIndexCache(root string, opt IndexOptions, ttl time.Duration) *IndexCache {
	if root == "" {
		if home, err := os.UserHomeDir(); err == nil {
			root = home
		} else {
			root = "/"
		}
	}
	return &IndexCache{root: root, opt: opt, ttl: ttl, now: time.Now, walk: Walk}
}

// Get answers with the index. A fresh one is returned as is. A stale one is
// returned at once while a new walk starts behind it, since a minute-old list
// of folders is nearly always right and a wait is always felt. With nothing
// at all yet it waits up to `wait` for the first walk, then returns what that
// walk has found so far, marked partial.
func (c *IndexCache) Get(wait time.Duration) *Index {
	c.mu.Lock()
	if c.done != nil && c.now().Sub(c.done.BuiltAt) < c.ttl {
		d := c.done
		c.mu.Unlock()
		return d
	}
	finished := c.startLocked()
	if c.done != nil {
		d := c.done
		c.mu.Unlock()
		return d
	}
	c.mu.Unlock()

	select {
	case <-finished:
	case <-time.After(wait):
	}

	c.mu.Lock()
	defer c.mu.Unlock()
	if c.done != nil {
		return c.done
	}
	return &Index{Home: c.root, Folders: append([]Folder(nil), c.progress...), Partial: true, BuiltAt: c.now()}
}

// startLocked starts a walk unless one is under way, and returns the channel
// closed when the walk under way ends.
func (c *IndexCache) startLocked() chan struct{} {
	if c.building {
		return c.finished
	}
	c.building = true
	c.progress = nil
	c.finished = make(chan struct{})
	finished := c.finished
	go func() {
		defer close(finished)
		// A walk that outlives every reason for it (a home on a hung network
		// mount) is given up on rather than holding the one walk slot forever.
		ctx, cancel := context.WithTimeout(context.Background(), 2*time.Minute)
		defer cancel()
		complete := c.walk(ctx, c.root, c.opt, func(f Folder) {
			c.mu.Lock()
			c.progress = append(c.progress, f)
			c.mu.Unlock()
		})
		c.mu.Lock()
		defer c.mu.Unlock()
		c.done = &Index{
			Home:      c.root,
			Folders:   c.progress,
			Truncated: !complete,
			BuiltAt:   c.now(),
		}
		if c.done.Folders == nil {
			c.done.Folders = []Folder{}
		}
		c.progress = nil
		c.building = false
	}()
	return finished
}
