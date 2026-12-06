package server

// One login per account, so the one in use is never a dead duplicate.
//
// A machine collected several login files for one provider account: the
// sidecar kunai used to run named them `codex-<hash>-<email>-<plan>.json` and
// `xai-<email>.json`, kunai's own sign-in names them `codex-<account>.json` and
// `grok-<who>.json`, and signing in again through either added another. A
// provider that rotates refresh tokens revokes the older file's token when the
// newer one is issued or refreshed, so all but one of them is dead, and which
// one kunai read decided whether the app said "signed out". Picking the newest
// (newestLogin) makes the choice right; this makes it unnecessary, by moving
// the superseded files aside: into `superseded/` beside them, never deleted,
// since a login is somebody's credential and a wrong guess must be undoable.
//
// It runs when kunai starts (which tidies a machine that already has
// duplicates) and after every sign-in from the app.

import (
	"encoding/json"
	"log"
	"os"
	"path/filepath"
	"sort"
	"strings"
)

// tidyLogins moves aside every provider login that a newer one for the same
// account supersedes. Errors are logged and skipped: tidying is a courtesy,
// and failing it must never stand between anybody and a session.
func tidyLogins(dataDir string) {
	if dataDir == "" {
		return
	}
	dir := providerAuthDir(dataDir)
	// Codex: grouped by the ChatGPT account inside each file.
	codexFiles, _ := filepath.Glob(filepath.Join(dir, "codex-*.json"))
	byAccount := map[string][]string{}
	for _, p := range codexFiles {
		if id := codexAccountOf(p); id != "" {
			byAccount[id] = append(byAccount[id], p)
		}
	}
	for _, files := range byAccount {
		supersede(dir, newestOf(files), files)
	}
	// Grok: kunai's own sign-in (grok-*.json) supersedes every login the old
	// sidecar sign-in wrote (xai-*.json): one Grok provider runs on one login,
	// and the sidecar's shape cannot even be refreshed. Among kunai's own, the
	// newest wins as for Codex.
	own, _ := filepath.Glob(filepath.Join(dir, "grok-*.json"))
	if len(own) > 0 {
		old, _ := filepath.Glob(filepath.Join(dir, "xai-*.json"))
		supersede(dir, newestOf(own), append(own, old...))
	}
}

// supersede keeps `keep` and moves the rest of files to superseded/.
func supersede(dir, keep string, files []string) {
	if len(files) < 2 || keep == "" {
		return
	}
	sort.Strings(files)
	for _, p := range files {
		if p == keep {
			continue
		}
		dst := filepath.Join(dir, "superseded", filepath.Base(p))
		if err := os.MkdirAll(filepath.Dir(dst), 0o700); err != nil {
			log.Printf("provider logins: %v", err)
			return
		}
		if err := os.Rename(p, dst); err != nil {
			log.Printf("provider logins: could not move aside %s: %v", filepath.Base(p), err)
			continue
		}
		log.Printf("provider logins: %s is superseded by %s, moved to superseded/", filepath.Base(p), filepath.Base(keep))
	}
}

// newestOf is the most recently written of paths.
func newestOf(paths []string) string {
	best, bestAt := "", int64(0)
	for _, p := range paths {
		fi, err := os.Stat(p)
		if err != nil || fi.IsDir() {
			continue
		}
		if at := fi.ModTime().UnixNano(); best == "" || at > bestAt {
			best, bestAt = p, at
		}
	}
	return best
}

// codexAccountOf reads the ChatGPT account a Codex login is for, "" when the
// file says nothing (such a file is never moved: there is nothing to compare).
// Both shapes: the flat one kunai and the old sidecar write, and the codex
// CLI's nested `tokens`.
func codexAccountOf(path string) string {
	b, err := os.ReadFile(path)
	if err != nil {
		return ""
	}
	var f struct {
		AccountID string `json:"account_id"`
		Tokens    struct {
			AccountID string `json:"account_id"`
		} `json:"tokens"`
	}
	if json.Unmarshal(b, &f) != nil {
		return ""
	}
	if id := strings.TrimSpace(f.AccountID); id != "" {
		return id
	}
	return strings.TrimSpace(f.Tokens.AccountID)
}
