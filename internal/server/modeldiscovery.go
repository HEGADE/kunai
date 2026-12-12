package server

// Model discovery: read the newest version per Claude family (opus/sonnet/haiku/
// fable) straight from the claude binary, so the app's model picker always matches
// the CLI's own /model list -- a new model (Opus 5) shows up the moment the CLI
// knows it, with no hardcoded list, no release, and no model call. The binary
// bakes in every model id it can serve (e.g. "claude-opus-5"); we take the highest
// version per family. Cached per binary (path+size+mtime) because the executable
// is large (~260MB), and the scan streams it rather than loading it whole.

import (
	"encoding/json"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"sync"
)

// claudeModelIDRe matches a baked-in model id and captures family + major + minor.
var claudeModelIDRe = regexp.MustCompile(`claude-(opus|sonnet|haiku|fable)-([0-9]+)(?:-([0-9]+))?`)

type modelVersionCache struct {
	mu   sync.Mutex
	key  string
	vers map[string]string
	// scanning is the key a scan is running for ("" when none), so a request
	// never starts a second one and never waits on the first.
	scanning string
	// loaded is set once the persisted copy has been read (or found missing).
	loaded bool
	// scan reads the binary; a var so a test can count and pace scans.
	scan func(path string) map[string]string
}

// modelVersionsFile keeps the last scan across restarts. The scan reads the
// whole ~260MB binary, which took 3.4s of the first GET /api/stats after a
// boot (measured: the boot warm-up and the request raced for the same lock,
// and the request lost), and a restart is exactly when every client asks for
// stats at once. The file is keyed by the binary's path, size and mtime, so
// an updated CLI is never answered from a stale copy for longer than one scan.
const modelVersionsFile = "model-versions.json"

type persistedModelVersions struct {
	Key  string            `json:"key"`
	Vers map[string]string `json:"vers"`
}

// discoverModelVersions returns family -> newest version ("opus"->"5",
// "haiku"->"4.5") from the default account's claude binary, or nil if it can't be
// read (a wrapper script, a missing binary): the client then falls back to the
// version learned from real sessions, then to its seed.
//
// It never blocks on the scan. A known binary answers from memory or from the
// persisted copy; a new one (first boot, an updated CLI) starts one scan in the
// background and answers with what it had, which is the previous CLI's list or
// nil. A stats request is what every client sends at startup, so it must not
// wait seconds on a file read whose answer changes once per CLI release.
func (s *Server) discoverModelVersions() map[string]string {
	bin := s.resolveCLI("").Bin
	if bin == "" {
		bin = "claude"
	}
	path, err := exec.LookPath(bin)
	if err != nil {
		return nil
	}
	if resolved, err := filepath.EvalSymlinks(path); err == nil {
		path = resolved
	}
	fi, err := os.Stat(path)
	if err != nil {
		return nil
	}
	key := path + "|" + strconv.FormatInt(fi.Size(), 10) + "|" + strconv.FormatInt(fi.ModTime().UnixNano(), 10)
	return s.modelVers.get(key, path, s.cfg.DataDir)
}

// get is discoverModelVersions past the binary lookup, split out so the
// never-block rule is testable without a 260MB file.
func (c *modelVersionCache) get(key, path, dataDir string) map[string]string {
	c.mu.Lock()
	defer c.mu.Unlock()
	if !c.loaded {
		c.loaded = true
		if p, ok := readModelVersions(dataDir); ok && c.vers == nil {
			c.key, c.vers = p.Key, p.Vers
		}
	}
	if c.key == key && c.vers != nil {
		return c.vers
	}
	if c.scanning != key {
		c.scanning = key
		scan := c.scan
		if scan == nil {
			scan = scanClaudeModelVersions
		}
		go func() {
			vers := scan(path)
			c.mu.Lock()
			defer c.mu.Unlock()
			if c.scanning == key {
				c.scanning = ""
			}
			if vers == nil {
				return // keep what we had rather than forget it over a failed read
			}
			c.key, c.vers = key, vers
			writeModelVersions(dataDir, persistedModelVersions{Key: key, Vers: vers})
		}()
	}
	return c.vers
}

func readModelVersions(dataDir string) (persistedModelVersions, bool) {
	var p persistedModelVersions
	if dataDir == "" {
		return p, false
	}
	b, err := os.ReadFile(filepath.Join(dataDir, modelVersionsFile))
	if err != nil || json.Unmarshal(b, &p) != nil || p.Key == "" || len(p.Vers) == 0 {
		return persistedModelVersions{}, false
	}
	return p, true
}

func writeModelVersions(dataDir string, p persistedModelVersions) {
	if dataDir == "" {
		return
	}
	b, err := json.Marshal(p)
	if err != nil {
		return
	}
	dst := filepath.Join(dataDir, modelVersionsFile)
	tmp := dst + ".tmp"
	if os.WriteFile(tmp, b, 0o600) == nil {
		_ = os.Rename(tmp, dst)
	}
}

// scanClaudeModelVersions streams the binary and returns the highest version per
// family. Streaming with an overlap keeps a model id from being split across a
// read boundary without holding the whole 260MB file in memory.
func scanClaudeModelVersions(path string) map[string]string {
	f, err := os.Open(path)
	if err != nil {
		return nil
	}
	defer f.Close()

	best := map[string]int{} // family -> major*100+minor, for comparison
	out := map[string]string{}
	consider := func(b []byte) {
		for _, m := range claudeModelIDRe.FindAllSubmatch(b, -1) {
			fam := string(m[1])
			major, _ := strconv.Atoi(string(m[2]))
			minor := 0
			// A 1-2 digit second segment is a minor version (opus-4-8 -> 4.8); a
			// longer one is a date (opus-4-20250514), not a minor, so ignore it.
			if len(m[3]) > 0 && len(m[3]) <= 2 {
				minor, _ = strconv.Atoi(string(m[3]))
			}
			if score := major*100 + minor; score > best[fam] {
				best[fam] = score
				if minor > 0 {
					out[fam] = strconv.Itoa(major) + "." + strconv.Itoa(minor)
				} else {
					out[fam] = strconv.Itoa(major)
				}
			}
		}
	}

	const chunk = 4 << 20
	const overlap = 64 // longer than any model id, so one is never split in two
	buf := make([]byte, chunk)
	var tail []byte
	for {
		n, err := f.Read(buf)
		if n > 0 {
			window := append(tail, buf[:n]...)
			consider(window)
			if len(window) > overlap {
				tail = append(tail[:0], window[len(window)-overlap:]...)
			} else {
				tail = append(tail[:0], window...)
			}
		}
		if err != nil {
			break
		}
	}
	if len(out) == 0 {
		return nil
	}
	return out
}
