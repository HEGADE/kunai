package server

// X-ray: where an agent's tokens and money went, and what to change.
//
// internal/usagestats does the work, from the index the usage scan already
// keeps; this file is the wire. The summary is served from that index and never
// scans inside a request (a stale one kicks the same background refresh the
// Usage page does, so the two share one scan and one schedule). The drill-down
// reads the one transcript asked for, on demand, and keeps nothing.

import (
	"errors"
	"net/http"
	"strconv"

	"github.com/hegade/kunai/internal/usagestats"
)

func (s *Server) xrayRoutes(mux *http.ServeMux) {
	mux.HandleFunc("GET /api/xray", s.handleXRay)
	mux.HandleFunc("GET /api/xray/session/{id}", s.handleXRaySession)
}

type xrayResponse struct {
	*usagestats.XRay
	Machine   string `json:"machine,omitempty"`
	Scanning  bool   `json:"scanning"`
	ScannedAt int64  `json:"scanned_at,omitempty"`
	ScanMS    int64  `json:"scan_ms"`
	IndexKB   int64  `json:"index_kb"`
}

func (s *Server) handleXRay(w http.ResponseWriter, r *http.Request) {
	if s.usageStats == nil {
		writeErr(w, http.StatusServiceUnavailable, "x-ray needs a data dir")
		return
	}
	days, _ := strconv.Atoi(r.URL.Query().Get("days"))
	if days < 0 || days > 3650 {
		days = 0
	}
	if s.usageStats.Stale(usageMaxAge) {
		go s.usageStats.Refresh()
	}
	_, st := s.usageStats.Report()
	resp := xrayResponse{Scanning: st.Scanning, ScannedAt: st.ScannedAt, Machine: s.selfID()}
	if st.ScannedAt != 0 {
		resp.XRay = s.usageStats.XRay(usagestats.XRayQuery{Days: days})
	}
	ls := s.usageStats.LastScan()
	resp.ScanMS, resp.IndexKB = ls.Took.Milliseconds(), ls.IndexBytes/1024
	writeJSON(w, http.StatusOK, resp)
}

func (s *Server) handleXRaySession(w http.ResponseWriter, r *http.Request) {
	if s.usageStats == nil {
		writeErr(w, http.StatusServiceUnavailable, "x-ray needs a data dir")
		return
	}
	d, err := s.usageStats.Session(r.PathValue("id"))
	if errors.Is(err, usagestats.ErrNoSession) {
		writeErr(w, http.StatusNotFound, "no such session in the usage index yet")
		return
	}
	if err != nil {
		writeErr(w, http.StatusInternalServerError, err.Error())
		return
	}
	writeJSON(w, http.StatusOK, d)
}

// selfID names this machine the way the machine list does, or "" when it has
// no public address (a local-mode install is one machine by definition).
func (s *Server) selfID() string {
	if m, ok := selfMachine(s.cfg.PublicURL); ok {
		return m.ID
	}
	return ""
}
