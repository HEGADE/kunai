//go:build kunai_pprof

// The profiler, for measuring the server: built only with
// `go build -tags kunai_pprof`, so no shipped binary carries it. With the tag,
// KUNAI_PPROF=127.0.0.1:6060 serves net/http/pprof on that address (keep it
// on loopback: a profile shows what the process is doing, prompts included).

package main

import (
	"log"
	"net/http"
	_ "net/http/pprof"
	"os"
)

func init() {
	addr := os.Getenv("KUNAI_PPROF")
	if addr == "" {
		return
	}
	go func() {
		log.Printf("pprof on http://%s/debug/pprof/", addr)
		if err := http.ListenAndServe(addr, nil); err != nil {
			log.Printf("pprof: %v", err)
		}
	}()
}
