package checkpoint

import (
	"bytes"
	"context"
	"fmt"
	"os"
	"os/exec"
	"strings"
	"time"
)

// Every git child this package starts is bounded, and that is a correctness rule
// rather than tidiness: a capture runs on every turn of every session, on
// whatever folder the session happens to be in, with nobody watching it. One ran
// `git add -A` over ~90GB of untracked build output and took all the RAM on the
// machine, four times in an hour, and each OOM kill took kunai and every session
// down with it. The caller had stopped WAITING for that git after 20 seconds,
// which is not the same as stopping it: it kept running in the background.
//
// So a deadline here KILLS the child, the whole process group goes with it (git
// forks helpers of its own), and on Linux the child runs at the lowest CPU and IO
// priority so even a capture that is allowed cannot starve the machine.
const (
	// quickTimeout bounds the small plumbing calls (rev-parse, for-each-ref,
	// update-ref, diff --name-status). They answer in milliseconds on any sane repo.
	quickTimeout = 30 * time.Second

	// restoreTimeout bounds a restore's working-tree rewrite. It is generous because
	// a person asked for it and is waiting, and killing a read-tree -u halfway is
	// worse than letting it finish; but it is still finite.
	restoreTimeout = 5 * time.Minute

	// killGrace is how long Wait may sit after the group was killed before the
	// pipes are abandoned (exec.Cmd.WaitDelay), in case something outside the
	// group inherited them.
	killGrace = 2 * time.Second
)

// gitBin is the git executable. A variable only so a test can stand in a fake
// git that hangs, to prove a deadline kills it.
var gitBin = "git"

// identityEnv gives commit-tree an author/committer. The user's repo may have none
// configured (fresh CI, a repo without `git config user.*`). A fixed kunai
// identity keeps checkpoints working everywhere; it only ever tags shadow-ref
// commits the user never sees, so it does not touch their own commit identity.
var identityEnv = []string{
	"GIT_AUTHOR_NAME=kunai", "GIT_AUTHOR_EMAIL=kunai@localhost",
	"GIT_COMMITTER_NAME=kunai", "GIT_COMMITTER_EMAIL=kunai@localhost",
}

// command builds a bounded git child: killed with its whole process group when
// ctx ends, and lowered in priority once started (see start).
func command(ctx context.Context, dir string, extraEnv []string, args ...string) *exec.Cmd {
	cmd := exec.CommandContext(ctx, gitBin, args...)
	cmd.Dir = dir
	cmd.Env = append(append(os.Environ(), identityEnv...), extraEnv...)
	cmd.SysProcAttr = groupAttr()
	cmd.Cancel = func() error { return killGroup(cmd) }
	cmd.WaitDelay = killGrace
	return cmd
}

// start starts cmd and drops it to background priority. The few microseconds
// between the two are run at normal priority, which costs nothing.
func start(cmd *exec.Cmd) error {
	if err := cmd.Start(); err != nil {
		return err
	}
	lowerPriority(cmd.Process.Pid)
	return nil
}

// gitCtx runs git under ctx and returns its combined output.
func gitCtx(ctx context.Context, dir string, extraEnv []string, args ...string) (string, error) {
	cmd := command(ctx, dir, extraEnv, args...)
	var out bytes.Buffer
	cmd.Stdout, cmd.Stderr = &out, &out
	err := start(cmd)
	if err == nil {
		err = cmd.Wait()
	}
	if err != nil {
		if ctx.Err() != nil {
			err = fmt.Errorf("%w (%v)", ctx.Err(), err)
		}
		return out.String(), fmt.Errorf("git %s: %w: %s", strings.Join(args, " "), err, strings.TrimSpace(out.String()))
	}
	return out.String(), nil
}

// git runs a quick plumbing call under quickTimeout.
func git(dir string, args ...string) (string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), quickTimeout)
	defer cancel()
	return gitCtx(ctx, dir, nil, args...)
}
