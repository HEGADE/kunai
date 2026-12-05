package fsbrowse

import (
	"os"
	"path/filepath"
	"runtime"
	"strings"
)

// maxRepoProbes bounds the per-listing cost of marking repositories. A folder
// with thousands of children (a node_modules somebody wandered into) still
// lists; only the first few hundred folders are asked whether they are a
// checkout, which is more than a picker ever shows on one screen.
const maxRepoProbes = 300

// protectedHome is what macOS guards with a consent prompt: touching anything
// inside one of these, even to ask whether `.git` exists, makes the system ask
// the person whether kunai may read their Documents. Listing the home folder
// must not do that (see the restraint in List), so these children are never
// probed from there. Once somebody has walked into one of them they have
// already been asked, and probing inside is no longer a surprise.
var protectedHome = map[string]bool{
	"Desktop": true, "Documents": true, "Downloads": true, "Library": true,
	"Movies": true, "Music": true, "Pictures": true, "Public": true, "Applications": true,
}

// mayProbe reports whether a child of dir may be looked inside. It is the
// macOS consent rule above plus /Volumes, whose children are removable and
// network volumes that each carry a prompt of their own.
func mayProbe(goos, home, dir, name string) bool {
	if goos != "darwin" {
		return true
	}
	if dir == "/Volumes" {
		return false
	}
	return !(home != "" && dir == home && protectedHome[name])
}

// markRepos tags each folder that is a git checkout, and its branch, so the
// picker can tell a codebase from a folder of codebases at a glance.
func markRepos(dir string, entries []Entry) {
	home, _ := os.UserHomeDir()
	probes := 0
	for i := range entries {
		e := &entries[i]
		if !e.Dir || !mayProbe(runtime.GOOS, home, dir, e.Name) {
			continue
		}
		if probes++; probes > maxRepoProbes {
			return
		}
		e.Repo, e.Branch = repoAt(e.Path)
	}
}

// repoAt reads whether path is a checkout and which branch it is on, from
// .git itself: a directory in an ordinary clone, a "gitdir:" file in a
// worktree. A detached head is a repository with no branch to name.
func repoAt(path string) (bool, string) {
	git := filepath.Join(path, ".git")
	info, err := os.Lstat(git)
	if err != nil {
		return false, ""
	}
	headDir := git
	if !info.IsDir() {
		b, err := os.ReadFile(git)
		if err != nil {
			return true, ""
		}
		ref, ok := strings.CutPrefix(strings.TrimSpace(string(b)), "gitdir:")
		if !ok {
			return true, ""
		}
		headDir = strings.TrimSpace(ref)
		if !filepath.IsAbs(headDir) {
			headDir = filepath.Join(path, headDir)
		}
	}
	b, err := os.ReadFile(filepath.Join(headDir, "HEAD"))
	if err != nil {
		return true, ""
	}
	branch, ok := strings.CutPrefix(strings.TrimSpace(string(b)), "ref: refs/heads/")
	if !ok {
		branch = ""
	}
	return true, branch
}
