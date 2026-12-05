//go:build unix

package main

import (
	"os"

	"golang.org/x/sys/unix"
)

// redirectStd points this process's stdout and stderr at f, so a panic's
// trace and anything a library prints land in the log too, not only what
// goes through the log package.
func redirectStd(f *os.File) {
	_ = unix.Dup2(int(f.Fd()), int(os.Stdout.Fd()))
	_ = unix.Dup2(int(f.Fd()), int(os.Stderr.Fd()))
}
