package server

import (
	"context"
	"net/http"
	"os"
	"os/exec"
	"runtime"
	"runtime/debug"
	"strings"
	"sync"
	"time"

	"github.com/hegade/kunai/internal/power"
)

// Stats is the home-screen snapshot of the host and the kunai process. Fields
// the platform can't provide are zero and hidden by the client.
type Stats struct {
	Hostname      string  `json:"hostname"`
	OS            string  `json:"os"`
	Arch          string  `json:"arch"`
	Sessions      int     `json:"sessions"`
	UptimeSec     int64   `json:"uptime_sec"`        // host uptime
	Load1         float64 `json:"load1"`             // 1-minute load average
	MemTotal      uint64  `json:"mem_total"`         // bytes
	MemAvailable  uint64  `json:"mem_available"`     // bytes
	DiskTotal     uint64  `json:"disk_total"`        // bytes (data dir filesystem)
	DiskFree      uint64  `json:"disk_free"`         // bytes
	Cores         int     `json:"cores"`             // logical CPUs
	ClaudeVersion string  `json:"claude_version"`    //
	KunaiVersion  string  `json:"kunai_version"`     // build revision
	Channel       string  `json:"channel,omitempty"` // release channel: "nightly", else stable/omitted
	// UpdatedBy is "app" when the Mac app keeps this server current and it
	// refuses to update itself (appmanaged.go), so a client offers the newer
	// app rather than an Update button that cannot work.
	UpdatedBy     string `json:"updated_by,omitempty"`
	KunaiUptime   int64  `json:"kunai_uptime_sec"`
	KeepAwake     bool   `json:"keep_awake"`           // idle-sleep hold currently held
	KeepAwakeSupp bool   `json:"keep_awake_supported"` // platform can hold it
	// CPUTempC is the hottest CPU sensor in degrees Celsius, 0 on macOS (which has
	// no unprivileged die temperature; it reports ThermalPressure instead, and the
	// client shows whichever the host has). ThermalTrip is set while the guardian
	// is holding everything stopped after a trip.
	CPUTempC    float64 `json:"cpu_temp_c"`
	ThermalTrip bool    `json:"thermal_trip"`
	// ThermalPressure is the macOS thermal pressure level ("nominal".."critical"),
	// empty on hosts that report real degrees instead (Linux). Apple Silicon has no
	// unprivileged die temperature, so this is what its guard runs on.
	ThermalPressure string `json:"thermal_pressure"`
	// The guard's live policy, so the Settings fan-out can render it without a
	// second fetch (it is tailnet-only and holds no secret).
	ThermalGuard    bool    `json:"thermal_guard"`
	ThermalSoftC    float64 `json:"thermal_soft_c"`
	ThermalMaxHours float64 `json:"thermal_max_hours"`
	// ThermalPrivileged is true when the admin grant (sudoers/polkit) that lets the
	// guard power the host off and hold the lid is actually in place, so the UI can
	// say "ready" instead of "needs setup".
	ThermalPrivileged bool    `json:"thermal_privileged"`
	ThermalHardC      float64 `json:"thermal_hard_c"`
	ThermalAction     string  `json:"thermal_action"` // "sleep" | "poweroff"
	KeepLid           bool    `json:"keep_lid"`       // lid-closed hold currently held
	KeepLidSupp       bool    `json:"keep_lid_supported"`
	// RateResets maps a usage window ("five_hour"/"seven_day") to the unix time
	// it resets, as last reported by the CLI. Drives scheduler previews.
	RateResets map[string]int64 `json:"rate_resets,omitempty"`
	// CLIs are the named Claude accounts a new session can pick on this machine,
	// in config order (the first is the default). Drives the New Session picker.
	CLIs []string `json:"clis,omitempty"`
	// ProviderModels maps a provider name to the upstream model it runs, so the
	// client can label a provider session with its real model (gpt-5.5) instead
	// of the Claude slot it was spawned under (Opus). Only proxy providers appear.
	ProviderModels map[string]string `json:"provider_models,omitempty"`
	// ProviderContextWindows carries model-tagged, effective native capacities.
	// Absent on older servers or routes without authoritative capability data.
	ProviderContextWindows map[string]providerContextWindow `json:"provider_context_windows,omitempty"`
	// ProviderKinds maps a provider name to which product it is ("codex", "grok",
	// "glm", "kimi"), so a client draws the right brand mark without guessing from
	// a name the owner typed.
	ProviderKinds map[string]string `json:"provider_kinds,omitempty"`
	// Failover is the per-machine account auto-failover opt-in, so the Settings
	// fan-out can render the toggle without a second fetch.
	Failover bool `json:"failover"`
	// ModelVersions maps a Claude family (opus/sonnet/haiku/fable) to the newest
	// version the CLI can serve, read from the claude binary. The picker labels
	// from it, so a new model shows up without a kunai release.
	ModelVersions map[string]string `json:"model_versions,omitempty"`
	// Power is the battery, absent on a machine without one (a desktop, a
	// server), which is how a client knows to show no Power page and no
	// battery glyph. PowerAlerts is the machine's alert policy, carried here so
	// the hub's fleet watch learns whether to say a peer went offline from the
	// same request that tells it the peer is alive (power.go).
	Power       *power.Status   `json:"power,omitempty"`
	PowerAlerts *power.Settings `json:"power_alerts,omitempty"`
}

var (
	serverStart     = time.Now()
	claudeVerMu     sync.Mutex
	claudeVerCached string
	claudeVerTried  time.Time
	kunaiVerOnce    sync.Once
	kunaiVerCached  string
)

func (s *Server) handleStats(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, s.collectStats())
}

// collectStats gathers everything GET /api/stats reports. Split out from the
// handler so the fleet socket can push exactly the same object: two code paths
// producing subtly different stats would be a bug nobody could see until a client
// mixed a pushed one with a fetched one.
func (s *Server) collectStats() *Stats {
	st := Stats{
		OS:            runtime.GOOS,
		Arch:          runtime.GOARCH,
		Sessions:      len(s.mgr.List()),
		Cores:         runtime.NumCPU(),
		KunaiVersion:  kunaiVersion(),
		Channel:       nightlyChannel(),
		KunaiUptime:   int64(time.Since(serverStart).Seconds()),
		KeepAwake:     s.awake.Enabled(),
		KeepAwakeSupp: s.awake.Supported(),
		RateResets:    s.sched.Resets(),
	}
	st.Hostname, _ = os.Hostname()
	if s.updatedByApp() {
		st.UpdatedBy = "app"
	}
	st.UptimeSec, st.Load1 = hostUptimeLoad()
	st.MemTotal, st.MemAvailable = memInfo()
	st.DiskTotal, st.DiskFree = diskInfo(s.cfg.DataDir)
	st.ClaudeVersion = claudeVersion()
	st.CPUTempC = cpuTemp()
	st.ThermalPressure = thermalPressure()
	st.ThermalTrip = s.guardian.tripped()
	gc := s.guardian.config()
	st.ThermalGuard, st.ThermalSoftC, st.ThermalMaxHours = gc.Enabled, gc.SoftC, gc.MaxHours
	st.ThermalHardC, st.ThermalAction = gc.HardC, gc.Action
	st.KeepLid, st.KeepLidSupp = s.lid.Enabled(), s.lid.Supported()
	st.ThermalPrivileged = thermalPrivileged()
	if s.failover != nil {
		st.Failover = s.failover.Enabled()
	}
	st.ModelVersions = s.discoverModelVersions()
	if s.power != nil {
		if bat, ok := s.powerReading(); ok {
			set := s.powerSettings()
			st.Power, st.PowerAlerts = &bat, &set
		}
	}
	if names := s.cliNames(); len(names) > 1 {
		st.CLIs = names // only worth sending when there is a real choice (accounts + providers)
	}
	if provs := s.providerList(); len(provs) > 0 {
		st.ProviderModels = make(map[string]string, len(provs))
		st.ProviderKinds = make(map[string]string, len(provs))
		st.ProviderContextWindows = make(map[string]providerContextWindow)
		for _, p := range provs {
			st.ProviderModels[p.Name] = providerDisplayModel(p)
			if capacity, ok := s.providerContext(p); ok {
				st.ProviderContextWindows[p.Name] = capacity
			}
			if k := providerKind(p); k != "" {
				st.ProviderKinds[p.Name] = k
			}
		}
	}
	return &st
}

// buildVersion is injected at build time via -ldflags "-X …server.buildVersion=".
// The Makefile sets it from `git describe`; direct `go build` leaves it empty
// and we fall back to the VCS revision the toolchain stamps.
var buildVersion = ""

// kunaiVersion reports the injected build version, else the VCS revision (short)
// stamped by the Go toolchain, else "dev".
func kunaiVersion() string {
	kunaiVerOnce.Do(func() {
		if buildVersion != "" {
			kunaiVerCached = buildVersion
			return
		}
		kunaiVerCached = "dev"
		info, ok := debug.ReadBuildInfo()
		if !ok {
			return
		}
		for _, s := range info.Settings {
			if s.Key == "vcs.revision" && s.Value != "" {
				if len(s.Value) > 7 {
					kunaiVerCached = s.Value[:7]
				} else {
					kunaiVerCached = s.Value
				}
			}
		}
	})
	return kunaiVerCached
}

// claudeVersion shells out and caches a version once it has one (the binary
// is the source of truth). A failure is NOT cached for good: on a first run
// Claude Code is often installed after kunai is already running, and a
// remembered failure kept telling the welcome cards it was missing until the
// server restarted, which on a Mac nobody does (it runs in the background).
// So a miss is retried, at most every claudeVerRetry.
func claudeVersion() string {
	claudeVerMu.Lock()
	defer claudeVerMu.Unlock()
	if claudeVerCached != "" || time.Since(claudeVerTried) < claudeVerRetry {
		return claudeVerCached
	}
	claudeVerTried = time.Now()
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	out, err := exec.CommandContext(ctx, "claude", "--version").Output()
	if f := strings.Fields(string(out)); err == nil && len(f) > 0 {
		claudeVerCached = strings.TrimSpace(f[0])
	}
	return claudeVerCached
}

// claudeVerRetry is how long a failed version check is believed.
const claudeVerRetry = 15 * time.Second

// hostUptimeLoad, memInfo, and diskInfo are platform-specific (stats_unix.go for
// darwin/linux, stats_windows.go for Windows); they return zero for values the
// platform can't provide.
