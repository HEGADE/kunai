// Command kunai is the self-hosted, relay-free server that wraps Claude Code and
// serves a mobile PWA over Tailscale. It binds to a tailnet address, drives one
// `claude` process per session over stdio, and bridges each to the phone over a
// WebSocket, with detached-reconnect resume and (later) Web Push.
package main

import (
	"context"
	"flag"
	"log"
	"os"
	"os/signal"
	"path/filepath"
	"runtime/debug"
	"strconv"
	"strings"

	"github.com/hegade/kunai/internal/push"
	"github.com/hegade/kunai/internal/server"
	"github.com/hegade/kunai/internal/session"
	"github.com/hegade/kunai/internal/tailnode"
	"github.com/hegade/kunai/internal/telemetry"
)

func main() {
	tuneGC()
	// Before any flag is defined: the options file can set the environment
	// several flag defaults are read from (options.go).
	logPath := applyOptionsFile()
	cfg := server.Config{}
	flag.StringVar(&cfg.Addr, "addr", envOr("KUNAI_ADDR", "127.0.0.1:8443"), "bind address (use the tailnet IP in production)")
	flag.StringVar(&cfg.TLSCert, "tls-cert", os.Getenv("KUNAI_TLS_CERT"), "TLS certificate (tailscale cert); empty = plain HTTP (dev only)")
	flag.StringVar(&cfg.TLSKey, "tls-key", os.Getenv("KUNAI_TLS_KEY"), "TLS key (tailscale cert)")
	flag.StringVar(&cfg.DefaultModel, "model", os.Getenv("KUNAI_MODEL"), "default model for new sessions (optional)")
	flag.StringVar(&cfg.DefaultEffort, "effort", os.Getenv("KUNAI_EFFORT"), "default reasoning effort for new sessions: low|medium|high|xhigh|max (optional)")
	flag.StringVar(&cfg.PublicURL, "public-url", os.Getenv("KUNAI_PUBLIC_URL"), "this machine's own tailnet origin (e.g. https://host.tailnet.ts.net:8443)")
	flag.StringVar(&cfg.HubURL, "hub-url", os.Getenv("KUNAI_HUB_URL"), "hub origin to forward Web Push wake-ups to (set on peer machines)")
	// Accepted and ignored. Serving the network is decided by whether a PIN is
	// set, in Settings; see internal/server/lanserver.go for why one switch and
	// not two. Still parsed so a service file written when it mattered keeps
	// starting, which is the only reason it is here.
	flag.BoolVar(&cfg.LAN, "lan", envBool("KUNAI_LAN", false), "deprecated and ignored: set a PIN under Network access in Settings instead")
	dataDir := flag.String("data", envOr("KUNAI_DATA", defaultDataDir()), "directory for VAPID keys, subscriptions, uploads")
	pushEmail := flag.String("push-email", os.Getenv("KUNAI_PUSH_EMAIL"), "VAPID contact (mailto) for Web Push")
	flag.BoolVar(&cfg.ThermalGuard, "thermal-guard", envBool("KUNAI_THERMAL_GUARD", false), "enable the thermal safety guard by default (stops all sessions when the host overheats)")
	flag.Float64Var(&cfg.ThermalSoftC, "thermal-soft-c", envFloat("KUNAI_THERMAL_SOFT_C", 90), "trip temperature in Celsius (Linux; 0 disables the temperature check)")
	flag.Float64Var(&cfg.ThermalMaxHours, "thermal-max-hours", envFloat("KUNAI_THERMAL_MAX_HOURS", 0), "stop unattended work after this many hours awake (0 = no cap)")
	flag.Float64Var(&cfg.ThermalHardC, "thermal-hard-c", envFloat("KUNAI_THERMAL_HARD_C", 0), "power-off ceiling in Celsius, used only with -thermal-action=poweroff (0 = never)")
	flag.StringVar(&cfg.ThermalAction, "thermal-action", envOr("KUNAI_THERMAL_ACTION", "sleep"), "what a hard trip does: sleep (stop and cool) or poweroff (needs the install-time privilege)")
	tgToken := flag.String("telegram-token", os.Getenv("KUNAI_TELEGRAM_TOKEN"), "Telegram bot token (empty disables the bot)")
	tgAllowed := flag.String("telegram-allow", os.Getenv("KUNAI_TELEGRAM_ALLOW"), "comma-separated Telegram user ids allowed to drive kunai")
	flag.BoolVar(&cfg.TelegramDetail, "telegram-detail", envBool("KUNAI_TELEGRAM_DETAIL", false), "send tool inputs and outputs to Telegram (file contents and command output leave the machine)")
	// Accepted and ignored: Codex and Grok always run on kunai's own proxies now.
	// Kept so a service file that still passes them does not stop kunai starting.
	flag.Bool("native-codex", true, "no effect (kept for older service files)")
	flag.Bool("native-grok", true, "no effect (kept for older service files)")
	useNode := flag.Bool("tsnet", envBool("KUNAI_TSNET", false), "join your tailnet as a device of its own and serve the app there on 443, with no Tailscale app needed on this machine")
	nodeName := flag.String("tsnet-hostname", os.Getenv("KUNAI_TSNET_HOSTNAME"), "device name for -tsnet (default kunai-<this machine>)")
	flag.String(optionsFlag, "", "read startup options from this JSON file ({args, env, log}); a leading ~/ is the home folder. Used by the Mac app's background agent")
	flag.BoolVar(&cfg.NoSelfUpdate, "no-self-update", envBool("KUNAI_NO_SELF_UPDATE", false), "refuse the in-place self-update (always on for a server inside the Mac app)")
	flag.Parse()
	redirectLog(logPath)
	cfg.DataDir = *dataDir
	// The host's own address, as configured, before a tailnet device may take
	// over PublicURL. The host certificate is renewed from this one.
	cfg.HostURL = cfg.PublicURL
	cfg.TelegramToken = *tgToken
	cfg.TelegramAllowed = parseIDs(*tgAllowed)
	// The anonymous install count: one event on first start and one per new
	// version, in the background, never blocking boot. Silent on a build with
	// no key, and with DO_NOT_TRACK=1 or KUNAI_TELEMETRY=0.
	telemetry.Report(cfg.DataDir, telemetry.ServerInfo(server.Version(), server.Channel()))

	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt)
	defer stop()

	// Before server.New, because the node's address becomes this machine's public
	// URL, and push, previews and the handoff link are all built from that.
	// The flag, or the switch in Settings (saved in the data dir). The flag wins
	// when set, so a service file that asks for the node always gets it.
	cfg.TSNetHostname = *nodeName
	var node *tailnode.Node
	if *useNode || tailnode.Wanted(cfg.DataDir) {
		node = startNode(ctx, &cfg, *nodeName)
		if node != nil {
			defer node.Close()
		}
	}

	mgr := session.NewManager()
	defer mgr.CloseAll()

	srv := server.New(cfg, mgr)
	if node != nil {
		srv.SetTailnetNode(node)
	}

	// The VAPID "subscriber" is the contact in the signed push token. Apple's Web
	// Push rejects a mailto: subscriber with 403 (so iPhones never got a single
	// notification) and requires an https: one, while Chrome/FCM accepts anything
	// — which is why desktop worked and iOS silently did not. The machine's own
	// public URL is a valid https contact and is exactly what an iOS-capable hub
	// already has; the mailto is only a fallback for a dev box with no public URL,
	// where iOS push cannot work anyway but FCM still can.
	subscriber := cfg.PublicURL
	if subscriber == "" && *pushEmail != "" {
		subscriber = "mailto:" + *pushEmail
	}
	if pm, err := push.New(filepath.Join(*dataDir, "push"), subscriber); err != nil {
		log.Printf("web push disabled: %v", err)
	} else {
		srv.SetPush(pm)
	}

	if err := srv.Run(ctx); err != nil && ctx.Err() == nil {
		log.Fatalf("server: %v", err)
	}
}

// startNode brings up kunai's own tailnet device and makes its address this
// machine's address.
//
// The device's address wins over -public-url, and it used to be the other way
// round, which made the Settings card ask for a restart for ever. install.sh
// writes -public-url into the service on every tailnet install, so the "unless
// -public-url says otherwise" case was the ORDINARY case: turn the device on,
// press Restart as the card asked, and come back to the same card asking again,
// closing your running sessions each time for nothing. The flag records the
// host's address at install time; turning the device on is a later and
// deliberate choice, so it is the one that holds. The flag's address is kept as
// HostURL, because the host's own certificate is still renewed from it.
//
// Boot never waits on the network. The address is the one the node had last
// time it ran (written only once it was actually running), so every start after
// the first sign-in adopts it from the first second. The first start has none:
// it is waiting for somebody to open a link, so kunai starts without it, the app
// shows the link, and the address is adopted on the next restart. Waiting for
// the node instead looked equivalent and was not: tsnet writes its state file
// the moment it starts, so "has it signed in before" read true on a brand new
// node and every boot stalled for the whole timeout on a login nobody had done.
// A node that cannot start at all is logged and skipped: the loopback listener
// still serves this machine, which is where you would go to find out why.
func startNode(ctx context.Context, cfg *server.Config, name string) *tailnode.Node {
	if name == "" {
		name = tailnode.DefaultHostname(server.Channel())
	}
	node := tailnode.New(tailnode.Dir(cfg.DataDir), name)
	if tailnode.WantTagged(cfg.DataDir) {
		node.SetTags([]string{tailnode.Tag})
	}
	if err := node.Start(ctx); err != nil {
		log.Printf("%v; continuing without it", err)
		return nil
	}
	if u := node.KnownURL(); u != "" {
		cfg.PublicURL = u
	}
	node.Adopt(cfg.PublicURL)
	return node
}

func defaultDataDir() string {
	if home, err := os.UserHomeDir(); err == nil {
		return filepath.Join(home, ".kunai")
	}
	return ".kunai"
}

// parseIDs reads the comma-separated Telegram user ids from a flag. Anything
// unparseable is dropped rather than guessed at: an id that does not survive
// this becomes a user who cannot use the bot, which is the safe direction.
func parseIDs(s string) []int64 {
	var out []int64
	for _, f := range strings.Split(s, ",") {
		f = strings.TrimSpace(f)
		if f == "" {
			continue
		}
		if id, err := strconv.ParseInt(f, 10, 64); err == nil {
			out = append(out, id)
		} else {
			log.Printf("telegram: ignoring unreadable user id %q", f)
		}
	}
	return out
}

func envOr(key, def string) string {
	if v := os.Getenv(key); v != "" {
		return v
	}
	return def
}

func envBool(key string, def bool) bool {
	if v := os.Getenv(key); v != "" {
		if b, err := strconv.ParseBool(v); err == nil {
			return b
		}
	}
	return def
}

func envFloat(key string, def float64) float64 {
	if v := os.Getenv(key); v != "" {
		if f, err := strconv.ParseFloat(v, 64); err == nil {
			return f
		}
	}
	return def
}

// gcPercent is how much the heap may grow past what is live before a
// collection. Go's default, 100, lets a 30 MB live heap sit at 60 MB, and
// kunai is a long-lived service on somebody's laptop where resident memory is
// what gets noticed while a little extra GC work is not. Measured on the same
// box under the same load: 50 held 30-33 MB where 100 peaked at 51, for the
// same CPU (0.18 s vs 0.19 s). GOGC in the environment still wins.
const gcPercent = 50

func tuneGC() {
	if os.Getenv("GOGC") == "" {
		debug.SetGCPercent(gcPercent)
	}
}
