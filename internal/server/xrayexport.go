package server

// The X-ray export's settings, on the wire. internal/xrayexport decides what
// an event may hold and when one is sent; this only reads and changes the
// choice. The project key is stored by the server, beside its other
// credentials in the data dir (0600), because the server is what sends: it is
// never returned, only a hint of it.

import (
	"encoding/json"
	"net/http"
	"os"

	"github.com/hegade/kunai/internal/xrayexport"
)

func (s *Server) initXRayExport() {
	if s.cfg.DataDir == "" || s.usageStats == nil {
		return
	}
	id := s.selfID()
	if id == "" {
		id, _ = os.Hostname()
	}
	s.xrayExport = xrayexport.New(s.cfg.DataDir, xrayexport.Env{Machine: id, KunaiVersion: kunaiVersion()}, s.usageStats)
	s.usageStats.SetSink(s.xrayExport)
}

func (s *Server) xrayExportRoutes(mux *http.ServeMux) {
	mux.HandleFunc("GET /api/xray/export", s.handleXRayExportGet)
	mux.HandleFunc("PUT /api/xray/export", s.handleXRayExportPut)
	mux.HandleFunc("POST /api/xray/export/backfill", s.handleXRayExportBackfill)
}

func (s *Server) handleXRayExportGet(w http.ResponseWriter, r *http.Request) {
	if s.xrayExport == nil {
		writeErr(w, http.StatusServiceUnavailable, "x-ray export needs a data dir")
		return
	}
	writeJSON(w, http.StatusOK, s.xrayExport.Status())
}

func (s *Server) handleXRayExportPut(w http.ResponseWriter, r *http.Request) {
	if s.xrayExport == nil {
		writeErr(w, http.StatusServiceUnavailable, "x-ray export needs a data dir")
		return
	}
	var u xrayexport.Update
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 16<<10)).Decode(&u); err != nil {
		writeErr(w, http.StatusBadRequest, "bad request")
		return
	}
	if err := s.xrayExport.Apply(u); err != nil {
		writeErr(w, http.StatusBadRequest, err.Error())
		return
	}
	writeJSON(w, http.StatusOK, s.xrayExport.Status())
}

func (s *Server) handleXRayExportBackfill(w http.ResponseWriter, r *http.Request) {
	if s.xrayExport == nil {
		writeErr(w, http.StatusServiceUnavailable, "x-ray export needs a data dir")
		return
	}
	if err := s.xrayExport.Backfill(); err != nil {
		writeErr(w, http.StatusConflict, err.Error())
		return
	}
	writeJSON(w, http.StatusOK, s.xrayExport.Status())
}
