//go:build !unix

package main

import "os"

func redirectStd(f *os.File) {
	os.Stdout = f
	os.Stderr = f
}
