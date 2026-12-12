package checkpoint

import (
	"bufio"
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"
)

// The caps on what one capture may stage beyond HEAD. A checkpoint is meant to
// hold what an agent turn did to source, which is kilobytes; what pushes a
// capture past these is build output, a dataset or a VM image somebody forgot to
// gitignore, and hashing that every turn is the failure this exists to stop:
// `git add -A` over ~90GB of untracked `desktop/target-*` directories ran on
// every turn, wrote 16GB into the repository's object store, ate all 15GB of RAM
// and got kunai OOM-killed four times in an hour. Undo of a turn is not worth
// that, and it is not even useful there, since a restore would then be hauling
// gigabytes of build output back and forth.
//
// Both caps are needed. Bytes catch the one 4GB file; the count catches a
// node_modules-shaped tree of tiny files whose bytes look harmless but whose
// listing, hashing and index entries do not.
const (
	MaxCaptureBytes int64 = 256 << 20
	MaxCaptureFiles       = 20000
)

// surveyTimeout bounds the full measurement taken once per session to name the
// offending directories. It lists and stats, never hashes, so this is plenty.
const surveyTimeout = 20 * time.Second

// DirSize is how much new or changed content sits under one directory.
type DirSize struct {
	Dir   string
	Bytes int64
	Files int
}

func (d DirSize) String() string { return d.Dir + " " + humanBytes(d.Bytes) }

// TooLargeError is a capture refused before anything was hashed, because what
// `add -A` would stage beyond HEAD is over a cap. Bytes and Files are at least
// these numbers: the count stops at the cap rather than walking the rest.
type TooLargeError struct {
	Bytes int64
	Files int
	Top   []DirSize // largest directories seen, biggest first
}

func (e *TooLargeError) Error() string {
	msg := fmt.Sprintf("checkpoint: working tree has over %s in %d+ new or changed files beyond HEAD (cap %s / %d files)",
		humanBytes(e.Bytes), e.Files, humanBytes(MaxCaptureBytes), MaxCaptureFiles)
	if len(e.Top) > 0 {
		names := make([]string, len(e.Top))
		for i, d := range e.Top {
			names[i] = d.String()
		}
		msg += "; largest: " + strings.Join(names, ", ")
	}
	return msg
}

// IsTooLarge reports whether err is a capture refused for size.
func IsTooLarge(err error) bool {
	var t *TooLargeError
	return errors.As(err, &t)
}

// tally sums what `add -A` would stage beyond HEAD.
type tally struct {
	bytes int64
	files int
	dirs  map[string]*DirSize
}

func (t *tally) over() bool { return t.bytes > MaxCaptureBytes || t.files > MaxCaptureFiles }

func (t *tally) top(n int) []DirSize {
	out := make([]DirSize, 0, len(t.dirs))
	for _, d := range t.dirs {
		out = append(out, *d)
	}
	sort.Slice(out, func(i, j int) bool {
		if out[i].Bytes != out[j].Bytes {
			return out[i].Bytes > out[j].Bytes
		}
		return out[i].Dir < out[j].Dir
	})
	if len(out) > n {
		out = out[:n]
	}
	return out
}

// pending measures what a capture would stage beyond HEAD without hashing any of
// it: tracked files modified in the working tree plus untracked, non-ignored files,
// sized by Lstat. With stopEarly it ends (and kills the listing) the moment a cap
// is crossed, which on a tree full of build output is long before the listing
// itself would finish. Staged-but-unmodified files are not counted: their objects
// are already in the store, so a capture adds nothing for them.
func pending(ctx context.Context, root string, stopEarly bool) (*tally, error) {
	t := &tally{dirs: map[string]*DirSize{}}
	for _, args := range [][]string{
		{"ls-files", "-m", "-z"},
		{"ls-files", "--others", "--exclude-standard", "-z"},
	} {
		stop, err := t.stream(ctx, root, stopEarly, args...)
		if err != nil {
			return t, err
		}
		if stop {
			return t, nil
		}
	}
	return t, nil
}

// stream reads one NUL-separated listing into t. It reports stop when a cap was
// crossed with stopEarly set, having killed the listing.
func (t *tally) stream(ctx context.Context, root string, stopEarly bool, args ...string) (stop bool, err error) {
	sub, cancel := context.WithCancel(ctx)
	defer cancel()
	cmd := command(sub, root, nil, args...)
	out, err := cmd.StdoutPipe()
	if err != nil {
		return false, err
	}
	if err := start(cmd); err != nil {
		return false, err
	}
	r := bufio.NewReaderSize(out, 64<<10)
	for {
		path, rerr := r.ReadString(0)
		if path = strings.TrimSuffix(path, "\x00"); path != "" {
			t.add(root, path)
			if stopEarly && t.over() {
				cancel() // kills the listing; what is left of it is not needed
				_ = cmd.Wait()
				return true, nil
			}
		}
		if rerr == io.EOF {
			break
		}
		if rerr != nil {
			cancel()
			_ = cmd.Wait()
			return false, rerr
		}
	}
	if err := cmd.Wait(); err != nil {
		if ctx.Err() != nil {
			return false, fmt.Errorf("checkpoint: measure: %w", ctx.Err())
		}
		return false, fmt.Errorf("checkpoint: measure: git %s: %w", strings.Join(args, " "), err)
	}
	return false, nil
}

func (t *tally) add(root, path string) {
	fi, err := os.Lstat(filepath.Join(root, filepath.FromSlash(path)))
	if err != nil {
		return // a modified tracked file that is now deleted adds nothing
	}
	var size int64
	if fi.Mode().IsRegular() {
		size = fi.Size()
	}
	t.bytes += size
	t.files++
	key := dirKey(path)
	d := t.dirs[key]
	if d == nil {
		d = &DirSize{Dir: key}
		t.dirs[key] = d
	}
	d.Bytes += size
	d.Files++
}

// dirKey buckets a path by its first two directory levels, which is where
// gitignore-worthy output lives (`desktop/target-xray`, `web/node_modules`) and
// which is specific enough to paste into .gitignore. A file nearer the root is
// its own bucket, so one forgotten 4GB image is named as itself.
func dirKey(path string) string {
	path = strings.TrimSuffix(path, "/")
	parts := strings.Split(path, "/")
	switch {
	case len(parts) >= 3:
		return parts[0] + "/" + parts[1]
	case len(parts) == 2:
		return parts[0]
	default:
		return path
	}
}

// Survey measures, in full, what a capture of dir would stage beyond HEAD and
// returns the largest directories. It exists for the one log line that tells the
// user WHAT to gitignore: the refusal itself stops counting at the cap, which on
// a path-sorted listing names only the first offender. It lists and stats but
// never hashes, runs at background priority, and is bounded by surveyTimeout; a
// survey cut short returns what it had.
func Survey(dir string, n int) []DirSize {
	root, err := repoRoot(dir)
	if err != nil {
		return nil
	}
	ctx, cancel := context.WithTimeout(context.Background(), surveyTimeout)
	defer cancel()
	t, _ := pending(ctx, root, false)
	if t == nil {
		return nil
	}
	return t.top(n)
}

func humanBytes(n int64) string {
	const unit = 1024
	if n < unit {
		return fmt.Sprintf("%dB", n)
	}
	div, exp := int64(unit), 0
	for m := n / unit; m >= unit && exp < 4; m /= unit {
		div *= unit
		exp++
	}
	return fmt.Sprintf("%.1f%cB", float64(n)/float64(div), "KMGTP"[exp])
}
