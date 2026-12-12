// Package server exposes the session manager over HTTP: a small JSON REST API,
// the /ws/app WebSocket bridge to the phone, and the embedded PWA. It binds to a
// tailnet address and (in production) terminates TLS with a `tailscale cert`
// certificate so the PWA runs in a secure context.
package server

import (
	"context"
	"crypto/tls"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"log"
	"mime"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"

	webpush "github.com/SherClockHolmes/webpush-go"
	"github.com/hegade/kunai/internal/awake"
	"github.com/hegade/kunai/internal/cliproxy/codex"
	"github.com/hegade/kunai/internal/delegate"
	"github.com/hegade/kunai/internal/dualwrite"
	"github.com/hegade/kunai/internal/fsbrowse"
	"github.com/hegade/kunai/internal/ghapp"
	"github.com/hegade/kunai/internal/lanauth"
	"github.com/hegade/kunai/internal/push"
	"github.com/hegade/kunai/internal/schedule"
	"github.com/hegade/kunai/internal/session"
	"github.com/hegade/kunai/internal/share"
	"github.com/hegade/kunai/internal/tailnode"
	"github.com/hegade/kunai/internal/telegram"
	"github.com/hegade/kunai/internal/usagestats"
	"github.com/hegade/kunai/internal/webui"
	"github.com/hegade/kunai/internal/xrayexport"
)

// When neither the request nor the machine config names one, every session
// falls back to these — so the composer always shows a real model and effort
// (never a blank "Model"/"Effort"), and resumed sessions (which don't carry a
// model/effort) default to Opus at high effort.
const (
	defaultModel  = "opus"
	defaultEffort = "high"
)

// Config holds server settings (populated from flags/env in cmd/kunai).
type Config struct {
	Addr          string // bind address, e.g. "100.x.y.z:8443" (tailnet IP)
	TLSCert       string // path to tailscale cert (empty = plain HTTP, dev only)
	TLSKey        string // path to tailscale key
	DefaultModel  string // optional default model for new sessions
	DefaultEffort string // optional default reasoning effort for new sessions
	DataDir       string // dir for uploads (and, via push, VAPID keys/subs)
	PublicURL     string // this machine's own tailnet origin, e.g. https://host.tailnet.ts.net:8443
	// HostURL is -public-url as configured: the HOST's address, which the host
	// certificate is renewed for. It differs from PublicURL only when kunai's
	// own tailnet device has taken over as this machine's address, and
	// certKeeper must keep renewing for the host regardless, or the host
	// listener's certificate would quietly expire 90 days later.
	HostURL string
	HubURL  string // if set, this is a peer that forwards push wake-ups to the hub at this URL
	// LAN is accepted and ignored. Serving the network is decided by whether a PIN
	// is set; the flag existed first and is kept only so a service file written
	// when it mattered still starts. See lanserver.go.
	LAN bool
	// Thermal guard defaults, seeded from flags/env. A persisted thermal.json
	// overrides these on boot; the Settings toggle overrides at runtime.
	ThermalGuard    bool    // enable the guardian by default
	ThermalSoftC    float64 // trip temperature in Celsius (0 = no temp check)
	ThermalMaxHours float64 // wall-clock cap on an unattended awake hold (0 = none)
	ThermalHardC    float64 // Phase 2 poweroff ceiling (0 = never)
	ThermalAction   string  // "sleep" (default) or "poweroff"
	// Telegram bot. Empty token means no bot, which is the default: it is an
	// opt-in second interface, and it reaches a third party.
	TelegramToken   string
	TelegramAllowed []int64 // Telegram user ids permitted to drive kunai
	TelegramDetail  bool    // let tool inputs and outputs leave the machine
	// TSNetHostname is the device name for kunai's own tailnet node, empty for
	// the default (kunai-<machine>). Used by the Settings switch, which can
	// start a node at runtime.
	TSNetHostname string
	// NoSelfUpdate refuses the in-place self-update, for an install something
	// else keeps current. A binary inside a Mac app bundle is treated the same
	// way without being told (see appmanaged.go).
	NoSelfUpdate bool
}

// Server wires the manager, config, and embedded PWA into an http.Handler.
type Server struct {
	// moves serialises the account moves of each session; see moveSession.
	moves session.IDLocks
	// dual watches for a conversation also open in another `claude` process
	// (elsewhere.go). Usable at its zero value.
	dual dualWatch
	// funnelStatusFn reads the current Funnel config. A field so the bind-conflict
	// diagnosis can be tested without a tailnet; nil means ask tailscale for real.
	funnelStatusFn func(gatePort int) funnelState
	// telegram is the Telegram channel state (token, who may use it, pending
	// pairings). Nil until startTelegram runs.
	telegram *telegram.Store
	// folders is the folder index the new-session picker searches
	// (GET /api/browse/index).
	folders    *fsbrowse.IndexCache
	cfg        Config
	mgr        *session.Manager
	pwa        fs.FS
	push       *push.Manager // optional; nil disables Web Push
	uploadsDir string
	// images is where a picture the agent drew lands, and its presence is what
	// turns image generation on. Nil when there is no data dir.
	images      *imageSink
	machines    *machineStore
	disco       discoveryCache
	awake       awake.Keeper             // opt-in keep-awake while locked/idle
	lid         lidKeeper                // opt-in, privileged: keep working with the lid shut
	sched       *schedule.Scheduler      // runs prompts at a time / after quota reset
	guardian    *guardian                // whole-machine thermal safety net
	clis        []CLIProfile             // named Claude CLIs (accounts) a session can run on
	clisMu      sync.RWMutex             // guards clis, which the Accounts settings edit live
	providers   *providerStore           // proxy-backed model sources (Codex, Grok, GLM)
	nativeCodex *nativeCodexManager      // kunai's own Codex proxy, a loopback port in this process
	nativeGrok  *nativeGrokManager       // kunai's own Grok proxy, likewise
	nowhere     *localProxy              // answers for a provider kunai cannot serve (guarded by routeMu)
	codexLogin  *nativeCodexLoginManager // Codex sign-ins from the app
	grokLogin   *grokLoginManager        // Grok sign-ins from the app
	baseCtx     context.Context          // server lifetime, for the provider proxies started on first use
	usage       *usageCache              // the default account's subscription quota windows
	codexUC     *codexUsageCache         // a Codex provider's ChatGPT quota (read from OpenAI's usage endpoint)
	grokUC      *grokUsageCache          // a Grok provider's xAI credit-billing quota
	sessionMeta *sessionMetaStore        // per-session pins and renames (nil without a data dir)
	login       *loginManager            // in-app account login flows (nil without a data dir)
	checkpoints *checkpointManager       // per-turn git snapshots for undo/revert
	failover    *failoverController      // opt-in: roll a walled session onto another account
	modelVers   modelVersionCache        // newest model version per family, read from the claude binary
	worktrees   *worktreeStore           // git worktrees, so several agents share one repo safely
	power       *powerState              // the battery, its alerts, and on the hub the fleet's (power.go)
	tgBot       *telegram.Bot            // the Telegram bot, for alerts it sends unasked; nil until startTelegram
	fleet       *fleetHub                // pushes the session list to clients instead of them polling for it
	usageStats  *usagestats.Collector    // what every session cost, read back out of the transcripts
	xrayExport  *xrayexport.Exporter     // opt-in: X-ray call metadata to the user's own PostHog
	// Pull-request review. gh is built lazily from the credentials on disk, and
	// prReviews binds a review session to the pull request and COMMIT it is a
	// review of, which the transcript cannot say and posting cannot do without.
	ghMu      sync.Mutex
	gh        *ghapp.App
	prReviews *prReviewStore
	// reviewRuns holds the phase machine of every review currently working. In
	// memory only: a review's progression is meaningless without the session
	// executing it, and that does not survive a restart either, so persisting it
	// would only create a state nothing could resume. What is persisted is the
	// outcome, on prReviews.
	reviewRuns *reviewRunners
	// diffs remembers a commit's changed files, so opening a finished review does
	// not wait on a GitHub round trip for a diff that cannot have changed.
	diffs *diffCache
	// reviewCfg is which account and model reviews run on, kept apart from the
	// session defaults so a review can never spend the window you are working in.
	reviewCfg *reviewConfigStore
	// delegates is the registry of delegations (internal/delegate, delegate.go).
	delegates *delegate.Registry
	// shares and gate are session sharing: a link worth one conversation, served
	// on a listener of its own so a guest can never reach the routes above. See
	// sharegate.go for why that is a separate mux rather than a middleware.
	shares *share.Store
	// lanAuth is the PIN and sessions guarding the network listener (lanauth.go);
	// lanNet owns the listeners themselves, which the PIN switches on and off.
	lanAuth *lanauth.Store
	lanNet  *lanServer
	// previews forwards a dev server the agent started onto this machine's
	// network address, so you can look at it from the phone. See preview.go.
	previews *previewForwarder
	// node is kunai's own device on the tailnet (-tsnet), nil in the ordinary
	// install that borrows the machine's Tailscale. See tailnetnode.go.
	node *tailnode.Node
	// nodes is the Settings switch's runtime half: a node turned on after boot,
	// and whether the booted one was turned off. See tailnetnode.go.
	nodes nodeState
	// access and gates are the tailnet's perimeter: who, by their Tailscale
	// identity, may use this machine over the tailnet. See tailnetgate.go.
	access     *tailnetAccess
	gates      tailnetGates
	gate       *shareGate
	funnelOurs *funnelOurs // the public ports this machine funnelled; see funnelours.go
	funnelMu   sync.Mutex
	funnelAt   time.Time // when the funnel port was last read (it shells out)
	funnelPort int

	// Which proxy each provider was last compiled onto, so the routing decision is
	// logged when it changes rather than on every /api/stats poll. Unthrottled it
	// wrote several lines a second and buried everything else in the journal,
	// which is the log you go to when a provider misbehaves.
	routeMu  sync.Mutex
	routeLog map[string]string

	// Account moves asked for mid-turn, waiting for the session to be idle
	// (pendingmove.go).
	pending pendingMoves
}

func New(cfg Config, mgr *session.Manager) *Server {
	// Go's mime table doesn't know these; without them the PWA manifest and
	// service worker can be served with a type some browsers reject.
	_ = mime.AddExtensionType(".webmanifest", "application/manifest+json")
	_ = mime.AddExtensionType(".js", "text/javascript")

	uploads := cfg.DataDir
	if uploads == "" {
		uploads = os.TempDir()
	}
	uploads = filepath.Join(uploads, "uploads")
	_ = os.MkdirAll(uploads, 0o700)

	machines := newMachineStore(filepath.Join(cfg.DataDir, "machines.json"))

	s := &Server{cfg: cfg, mgr: mgr, pwa: webui.FS(), uploadsDir: uploads, machines: machines, awake: awake.New(), lid: newLidKeeper(), usage: newUsageCache(), checkpoints: newCheckpointManager()}
	// Worktrees derive "who is using this one" from the live session list rather
	// than persisting it, since a persisted copy goes stale the moment a session
	// ends and the only thing it is used for is refusing to delete a worktree
	// somebody is working in.
	s.worktrees = newWorktreeStore(cfg.DataDir, mgr.List)
	s.folders = fsbrowse.NewIndexCache("", fsbrowse.DefaultIndexOptions, folderIndexTTL)
	// Spend, read back out of the transcripts. The index persists in the data dir,
	// so the expensive first pass happens once per machine rather than per boot.
	s.usageStats = usagestats.New(cfg.DataDir, s.usageRoots)
	s.initXRayExport()
	// Who may drive this machine over the tailnet besides its owner. See
	// tailnetgate.go.
	s.access = loadTailnetAccess(cfg.DataDir)
	// Anything that changes the session list wakes every connected client. Wired
	// before the first session can exist.
	s.fleet = newFleetHub()
	mgr.SetOnChange(s.fleet.notify)
	s.loadAwake() // re-apply a persisted keep-awake preference on boot
	s.loadLid()   // re-apply a persisted lid-closed preference (after boot-time unstick)
	s.guardian = newGuardian(mgr, s.awake, clampGuardConfig(guardConfig{
		Enabled:  cfg.ThermalGuard,
		SoftC:    cfg.ThermalSoftC,
		MaxHours: cfg.ThermalMaxHours,
		HardC:    cfg.ThermalHardC,
		Action:   cfg.ThermalAction,
	}))
	// On a trip the guard also drops the lid hold, so a closed-lid Mac can sleep.
	s.guardian.releaseLid = func() { _ = s.lid.Set(false) }
	s.loadThermal() // a persisted policy overrides the flag defaults
	s.initPower()   // the battery watcher's settings (power.json)
	s.clis = loadCLIs(cfg.DataDir)
	// Providers must exist before the first resolveCLI call below (the login
	// manager resolves the default binary), since resolveCLI now consults them.
	s.providers = newProviderStore(filepath.Join(cfg.DataDir, "providers.json"))
	// Somewhere for a picture the agent draws to land, and the switch that turns
	// drawing on: the proxy offers the image tool only once it has a saver, so
	// the capability is gated on being able to deliver the result rather than on
	// a separate flag that could disagree. See generatedimages.go.
	s.images = newImageSink(cfg.DataDir)
	if s.images != nil {
		codex.SetImageSaver(s.images)
	}
	s.nativeCodex = newNativeCodexManager(cfg.DataDir)
	s.nativeGrok = newNativeGrokManager(cfg.DataDir)
	s.codexLogin = newNativeCodexLoginManager(cfg.DataDir)
	s.grokLogin = newGrokLoginManager(cfg.DataDir)
	s.codexUC = &codexUsageCache{}
	s.grokUC = &grokUsageCache{dataDir: cfg.DataDir}
	s.reviewCfg = newReviewConfigStore(cfg.DataDir)
	s.failover = newFailoverController(s)
	s.failover.load()            // re-apply the persisted opt-in on boot (default off)
	s.registerDelegateTools()    // before any session exists: a toolset is fixed at spawn
	go s.discoverModelVersions() // warm the model-version cache off the request path
	go claudeVersion()           // and the CLI version, which the first stats request would otherwise shell for
	s.sched = schedule.New(filepath.Join(cfg.DataDir, "schedule.json"), s.fireJob)
	// Sharing needs somewhere to persist links, so like the other stores it is
	// only available with a data dir. The gate is constructed either way and simply
	// never started when there is nothing to serve.
	s.shares = share.NewStore(shareStorePath(cfg.DataDir))
	s.gate = newShareGate(s.shares, mgr, s.pwa, gatePortFile(cfg.DataDir), s.images.path(), s)
	// Which public ports kunai itself opened. Read at boot, because the repoint
	// it guards runs unattended and a restart must not turn a recorded fact back
	// into a guess.
	s.funnelOurs = newFunnelOurs(funnelOursFile(cfg.DataDir))
	// The lock on the network listener. Constructed always so the owner can set a
	// PIN before turning -lan on; the listener refuses to start without one.
	s.lanAuth = lanauth.Open(filepath.Join(cfg.DataDir, "lanauth.json"))
	// Always constructed, with or without a data dir: a review can run without
	// anywhere to persist its outcome, and a nil map here would panic the answer
	// hook rather than degrade.
	s.reviewRuns = newReviewRunners()
	s.diffs = newDiffCache()
	if cfg.DataDir != "" {
		s.sessionMeta = newSessionMetaStore(filepath.Join(cfg.DataDir, "sessionmeta.json"))
		s.prReviews = newPRReviewStore(filepath.Join(cfg.DataDir, "prreviews.json"))
		// New accounts log in with the same binary as the default profile, into a
		// fresh config dir under the data dir. The register callback saves a
		// completed account, called once from the login's finalize, so it lands
		// whether the user pasted a code or the browser completed it directly.
		s.login = newLoginManager(s.resolveCLI("").Bin, cfg.DataDir, func(p CLIProfile) {
			s.saveCLIs(append(s.cliList(), p))
			forgetAuthStatus() // a brand-new login must show as signed in at once
		})
	}
	return s
}

// armSession attaches the push notifier and the scheduler's rate-limit handler
// to a freshly created session (both live and scheduler-started ones).
func (s *Server) armSession(sess *session.Session) {
	if s.push != nil || s.cfg.HubURL != "" {
		sess.SetNotifier(s.pushNotifier())
	}
	if s.sched != nil {
		sess.SetRateLimitHandler(s.sched.NoteReset)
	}
	sess.SetLoopPersister(s.loopPersister()) // save a running loop so it survives a restart
	s.watchSession(sess, nil)                // hold prompts if a terminal opens this conversation too
	if s.checkpoints != nil {
		sess.SetCheckpointHook(func(seq uint64) { s.checkpoints.capture(sess.ID, sess.Cwd, seq) })
	}
	// One hook, because a session has one: failover reacts to a wall, and a
	// worktree still carrying a placeholder name takes one from what was asked
	// of it. Composed here rather than fought over.
	sess.SetTurnEndHook(func(rateLimited, inLoop bool) {
		if s.worktrees != nil {
			s.worktrees.nameFromFirstPrompt(sess.Cwd, sess.LastPromptText())
		}
		// A move somebody asked for while the turn ran goes first, and a
		// person's pick wins over failover's.
		if s.runPendingMove(sess) {
			return
		}
		if s.failover != nil {
			s.failover.onTurnEnd(sess, rateLimited, inLoop)
		}
	})
}

// SetPush enables Web Push wake-ups.
func (s *Server) SetPush(p *push.Manager) { s.push = p }

// Handler is the app as served on the machine's main address.
func (s *Server) Handler() http.Handler {
	if loopbackBind(s.cfg.Addr) {
		return s.wrap(s.routes(), nil)
	}
	return s.wrap(s.routes(), s.hostGate())
}

// tailnetHandler is the app as served on kunai's own tailnet device. The
// tailnet's perimeter, whatever the main address is: a node install usually
// binds loopback, and handing the node that listener's guard would refuse every
// request for not arriving on a loopback name. src is the node itself, which is
// the one that can say who a connection to it came from.
func (s *Server) tailnetHandler(src func() tailnetSource) http.Handler {
	return s.wrap(s.routes(), s.nodeGate(src))
}

// localHandler is the same app served to this machine only, over the loopback
// listener that runs alongside a tailnet one. Always guarded, and never handed
// the cross-machine CORS wildcard, whatever the main address is.
func (s *Server) localHandler() http.Handler { return s.wrap(s.routes(), nil) }

// wrap puts the perimeter on. With no tailnet gate it is loopback's: no
// wildcard origin, and the Host/Origin guard outside everything (websockets
// included) so no route can be added that skips it. With one it is the
// tailnet's: every request is identified with WhoIs and only the owner's
// devices get the app (tailnetgate.go). The gate sits inside cors so a refusal
// still carries the header that lets the app read why.
func (s *Server) wrap(mux http.Handler, gate *tailnetGate) http.Handler {
	if gate == nil {
		return localGuard(cors(logRequests(mux), false))
	}
	return cors(gate.wrap(logRequests(mux)), true)
}

// routes builds the route mux.
func (s *Server) routes() *http.ServeMux {
	mux := http.NewServeMux()
	mux.HandleFunc("GET /api/sessions", s.handleListSessions)
	mux.HandleFunc("POST /api/sessions", s.handleCreateSession)
	mux.HandleFunc("DELETE /api/sessions/{id}", s.handleCloseSession)
	mux.HandleFunc("PATCH /api/sessions/{id}", s.handleUpdateSessionMeta)
	mux.HandleFunc("POST /api/sessions/{id}/effort", s.handleSetEffort)
	mux.HandleFunc("POST /api/sessions/{id}/account", s.handleSetAccount)
	mux.HandleFunc("POST /api/sessions/{id}/elsewhere/dismiss", s.handleDismissElsewhere)
	mux.HandleFunc("POST /api/sessions/{id}/fork", s.handleForkSession)
	mux.HandleFunc("GET /api/sessions/{id}/history", s.handleOlderTurns)
	// An image the agent made, so a screenshot shows in the conversation. Owner
	// side only: this must never be registered on the share gate. See
	// sessionfile.go.
	mux.HandleFunc("GET /api/sessions/{id}/file", s.handleSessionFile)
	// Hand a terminal Claude Code session over to kunai. See handoff.go.
	mux.HandleFunc("POST /api/handoff", s.handleHandoff)
	mux.HandleFunc("GET /api/sessions/{id}/checkpoints", s.handleListCheckpoints)
	mux.HandleFunc("GET /api/sessions/{id}/revert", s.handleRevertPreview)
	mux.HandleFunc("POST /api/sessions/{id}/revert", s.handleRevert)
	mux.HandleFunc("GET /api/worktrees", s.handleWorktrees)
	mux.HandleFunc("POST /api/worktrees", s.handleCreateWorktree)
	mux.HandleFunc("DELETE /api/worktrees", s.handleDeleteWorktree)
	mux.HandleFunc("GET /api/worktrees/repo", s.handleIsRepo)
	mux.HandleFunc("GET /api/worktrees/setup", s.handleWorktreeSetup)
	mux.HandleFunc("GET /api/worktrees/branches", s.handleWorktreeBranches)
	mux.HandleFunc("POST /api/worktrees/merge", s.handleMergeWorktree)
	mux.HandleFunc("POST /api/worktrees/pr", s.handlePullRequestWorktree)
	mux.HandleFunc("GET /api/worktrees/settings", s.handleWorktreeSettings)
	mux.HandleFunc("POST /api/worktrees/settings", s.handleWorktreeSettings)
	mux.HandleFunc("GET /api/browse", s.handleBrowse)
	mux.HandleFunc("GET /api/browse/index", s.handleBrowseIndex)
	mux.HandleFunc("GET /api/history", s.handleHistory)
	mux.HandleFunc("DELETE /api/history/{id}", s.handleDeleteHistory)
	mux.HandleFunc("GET /api/stats", s.handleStats)
	mux.HandleFunc("GET /api/usage", s.handleUsage)
	mux.HandleFunc("GET /api/push/pubkey", s.handlePushKey)
	mux.HandleFunc("POST /api/push/subscribe", s.handlePushSubscribe)
	mux.HandleFunc("POST /api/push/unsubscribe", s.handlePushUnsubscribe)
	mux.HandleFunc("POST /api/push/relay", s.handlePushRelay)
	mux.HandleFunc("POST /api/upload", s.handleUpload)
	mux.HandleFunc("GET /api/machines", s.handleMachines)
	mux.HandleFunc("POST /api/machines", s.handleAddMachine)
	mux.HandleFunc("DELETE /api/machines/{id}", s.handleDeleteMachine)
	mux.HandleFunc("GET /api/machines/discover", s.handleDiscover)
	mux.HandleFunc("POST /api/update", s.handleUpdate)
	mux.HandleFunc("POST /api/awake", s.handleAwake)
	mux.HandleFunc("POST /api/lid", s.handleLid)
	mux.HandleFunc("GET /api/thermal", s.handleThermal)
	mux.HandleFunc("POST /api/thermal", s.handleThermal)
	mux.HandleFunc("GET /api/power", s.handlePower)
	mux.HandleFunc("PUT /api/power", s.handlePower)
	mux.HandleFunc("POST /api/power/relay", s.handlePowerRelay)
	mux.HandleFunc("POST /api/power/stop", s.handlePowerStop)
	// Pull-request review. Owner-only, and deliberately absent from the share
	// gate: these read the machine's repositories and can write to GitHub as the
	// bot, which is the last thing a public link should reach.
	mux.HandleFunc("GET /api/github/app", s.handleGitHubStatus)
	mux.HandleFunc("POST /api/github/app", s.handleSetGitHubApp)
	mux.HandleFunc("GET /api/github/pulls", s.handlePullRequests)
	mux.HandleFunc("GET /api/github/review-config", s.handleReviewConfig)
	mux.HandleFunc("POST /api/github/review-config", s.handleReviewConfig)
	mux.HandleFunc("POST /api/github/review", s.handleStartReview)
	mux.HandleFunc("GET /api/sessions/{id}/review", s.handleReviewDraft)
	mux.HandleFunc("POST /api/sessions/{id}/review/post", s.handlePostReview)
	// Bringing a finished review's session back so it can be asked something. Its
	// checkout is swept when it ends, so the ordinary reopen cannot work: see
	// prreviewreopen.go.
	mux.HandleFunc("POST /api/sessions/{id}/review/reopen", s.handleReopenReview)
	// Stopping a review that is still working. Not the same as interrupting its
	// turn, which the engine simply follows with the next phase: see
	// prreviewstop.go.
	mux.HandleFunc("POST /api/sessions/{id}/review/stop", s.handleStopReview)
	// Picking a stopped review up at the phase that did not finish, instead of
	// paying for the survey and the find phase a second time. See
	// prreviewresume.go for what that was costing.
	mux.HandleFunc("POST /api/sessions/{id}/review/resume", s.handleResumeReview)
	// Writing one finding's suggested change into the checkout the review read.
	// Owner-only like every /api route that is not on the share gate's allowlist,
	// which is what makes it safe to write files at all: see prreviewapply.go.
	mux.HandleFunc("POST /api/sessions/{id}/review/apply", s.handleApplyReviewFix)

	mux.HandleFunc("GET /api/failover", s.handleFailover)
	mux.HandleFunc("POST /api/failover", s.handleFailover)
	mux.HandleFunc("GET /api/clis", s.handleCLIs)
	mux.HandleFunc("POST /api/clis", s.handleCLIs)
	mux.HandleFunc("GET /api/providers", s.handleProviders)
	mux.HandleFunc("POST /api/providers", s.handleProviders)
	mux.HandleFunc("DELETE /api/providers/{name}", s.handleDeleteProvider)
	mux.HandleFunc("POST /api/sessions/{id}/provider-model", s.handleSetProviderModel)
	mux.HandleFunc("GET /api/providers/models", s.handleProviderModels)
	mux.HandleFunc("GET /api/delegations", s.handleDelegations)
	mux.HandleFunc("GET /api/providers/kinds", s.handleProviderKinds)
	mux.HandleFunc("POST /api/providers/login/start", s.handleProviderLoginStart)
	mux.HandleFunc("POST /api/providers/login/finish", s.handleProviderLoginFinish)
	mux.HandleFunc("POST /api/providers/login/status", s.handleProviderLoginStatus)
	mux.HandleFunc("POST /api/providers/login/cancel", s.handleProviderLoginCancel)
	mux.HandleFunc("GET /api/channels", s.handleChannels)
	mux.HandleFunc("POST /api/channels/{id}", s.handleChannelUpdate)
	mux.HandleFunc("POST /api/channels/{id}/requests/{code}", s.handleChannelApprove)
	mux.HandleFunc("DELETE /api/channels/{id}/people/{person}", s.handleChannelRevoke)
	mux.HandleFunc("GET /api/accounts", s.handleAccounts)
	mux.HandleFunc("DELETE /api/accounts/{name}", s.handleAccountRemove)
	mux.HandleFunc("POST /api/accounts/login/start", s.handleAccountLoginStart)
	mux.HandleFunc("POST /api/accounts/login/finish", s.handleAccountLoginFinish)
	mux.HandleFunc("POST /api/accounts/login/status", s.handleAccountLoginStatus)
	mux.HandleFunc("POST /api/accounts/login/cancel", s.handleAccountLoginCancel)
	mux.HandleFunc("GET /api/schedule", s.handleScheduleList)
	mux.HandleFunc("POST /api/schedule", s.handleScheduleCreate)
	mux.HandleFunc("PUT /api/schedule/{id}", s.handleScheduleReplace)
	mux.HandleFunc("DELETE /api/schedule/{id}", s.handleScheduleDelete)
	// Sharing, owner side. The guest's own routes are NOT here: they live on a
	// separate mux on a separate listener (sharegate.go), which is what keeps a
	// public link from ever reaching the handlers above.
	mux.HandleFunc("GET /api/shares", s.handleListShares)
	mux.HandleFunc("POST /api/shares", s.handleCreateShare)
	mux.HandleFunc("GET /api/sessions/{id}/share", s.handleGetShare)
	mux.HandleFunc("POST /api/shares/{token}/approve/{code}", s.handleApproveShare)
	mux.HandleFunc("POST /api/shares/{token}/deny", s.handleDenyShare)
	mux.HandleFunc("DELETE /api/shares/{token}", s.handleRevokeShare)
	mux.HandleFunc("GET /api/tailnet-node", s.handleTailnetNode)
	mux.HandleFunc("POST /api/tailnet-node", s.handleSetTailnetNode)
	mux.HandleFunc("GET /api/tailnet-access", s.handleTailnetAccess)
	mux.HandleFunc("POST /api/tailnet-access", s.handleSetTailnetAccess)
	mux.HandleFunc("POST /api/tailnet-node/tag", s.handleSetTailnetTag)
	mux.HandleFunc("POST /api/restart", s.handleRestart)
	mux.HandleFunc("GET /api/funnel", s.handleFunnelStatus)
	mux.HandleFunc("POST /api/funnel", s.handleFunnelOn)
	mux.HandleFunc("DELETE /api/funnel", s.handleFunnelOff)

	mux.HandleFunc("GET /ws/app/{id}", s.handleWS)
	// Machine-level pushes: the session list when it changes, stats on a timer the
	// server owns. Replaces the client polling every machine for both.
	mux.HandleFunc("GET /ws/fleet", s.handleFleetWS)
	// Servers the agent started, and forwarding one so a phone can see it.
	s.previewRoutes(mux)
	// What every session cost, priced from the transcripts.
	s.usageRoutes(mux)
	s.xrayRoutes(mux)
	s.xrayExportRoutes(mux)
	// The network listener's lock: signing in, and (owner side) managing it.
	s.lanAuthRoutes(mux)
	s.lanAdminRoutes(mux)

	mux.Handle("GET /", s.spaHandler())
	return mux
}

// Run starts the HTTP(S) server and blocks until ctx is cancelled.
func (s *Server) Run(ctx context.Context) error {
	s.baseCtx = ctx // the provider proxies live as long as the server does
	// One login per provider account: move aside any a newer one supersedes,
	// so a machine that collected duplicates is right from the first request.
	tidyLogins(s.cfg.DataDir)
	// The /kunai terminal-handoff command, kept in step with this binary. Written
	// here rather than by install.sh so a self-update is enough to get it.
	writeHandoffCommand(s.cfg.DataDir, s.cfg.PublicURL)
	srv := &http.Server{
		Addr:              s.cfg.Addr,
		Handler:           s.Handler(),
		ReadHeaderTimeout: 10 * time.Second,
	}
	// Serve this machine directly as well as over the network, so using kunai on
	// the machine it runs on never depends on the tailnet. See localAddr.
	if addr := localAddr(s.cfg.Addr); addr != "" {
		s.serveLocal(ctx, addr)
	}
	// And the rest of the network, when a PIN says to. Sync rather than a flag
	// check, so setting or clearing the PIN later moves the listeners too.
	s.lanNet = newLANServer(s, portOf(s.cfg.Addr))
	s.lanNet.Sync(ctx)
	// Previews forward onto the address this machine publishes, which is its
	// tailnet one. Empty on a loopback-only install, where nothing needs
	// forwarding because localhost already reaches the dev server.
	s.previews = newPreviewForwarder(ctx, hostOf(s.cfg.Addr))
	// On its own tailnet device, kunai serves the app there and forwards previews
	// there too: the phone reaches this machine by the node's address, which the
	// kernel knows nothing about, so a port opened anywhere else is unreachable.
	if s.node != nil {
		s.previews = newNodePreviewForwarder(ctx, s.node)
		node := s.node
		go s.node.Serve(ctx, s.tailnetHandler(func() tailnetSource { return node }))
	}
	// Bring the share listener back up when links survived the restart. Without
	// this a share persists in shares.json, looks live in the app, and answers 404
	// to the person holding it, because nothing is listening on the port Funnel
	// points at. Started only when something is actually shared, so a machine that
	// has never shared anything opens no extra listener at all.
	if s.shares != nil && s.gate != nil && !s.shares.Empty() {
		if err := s.gate.start(ctx); err != nil {
			logShare("could not reopen the public listener for existing links: %v", err)
		}
	}
	// Give back the tools of any session whose share ended without anybody
	// revoking it, which is what happens every time a link simply runs out.
	go s.reconcileShares(ctx)
	go s.sched.Run(ctx) // fire scheduled jobs while the server is up
	// The guardian wakes the phone the same way a finished turn does; push may
	// have been set after New, so wire the notifier here at launch.
	if s.push != nil || s.cfg.HubURL != "" {
		s.guardian.notify = s.pushNotifier()
	}
	go s.guardian.run(ctx)   // stop everything if the host overheats or runs too long
	go s.resumeLoops(ctx)    // restart any loop that was running when we last died
	go s.usagePollLoop(ctx)  // feed real window reset times to the scheduler, so reset jobs fire
	go s.loginSweepLoop(ctx) // kill abandoned account-login flows so they don't linger
	go s.discover(true)      // warm peer discovery so the first client load sees the fleet
	go s.elsewhereLoop(ctx)  // notice a terminal opening a conversation kunai is driving
	// Warm the spend index too. The first pass over a large corpus takes seconds,
	// and doing it here means the Usage page has an answer before anyone opens it
	// rather than showing a spinner on its first visit after every upgrade.
	go s.usageStats.Refresh()
	if s.xrayExport != nil {
		go s.xrayExport.Run(ctx) // sends only while something is queued
	}
	s.startReviewSweeper() // throw away the checkouts of reviews nobody is reading
	s.startTelegram(ctx)   // opt-in: drive a session from a Telegram chat
	go s.powerLoop(ctx)    // read the battery; on the hub, watch the fleet's and send their alerts
	go func() {
		<-ctx.Done()
		_ = s.awake.Set(false) // release the keep-awake hold on graceful shutdown
		_ = s.lid.Set(false)   // and drop the sticky lid hold, so nothing is stranded
		s.usageStats.Flush()   // a scan held back by the write limit is not lost
		shutCtx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
		defer cancel()
		_ = srv.Shutdown(shutCtx)
	}()

	if s.cfg.TLSCert != "" && s.cfg.TLSKey != "" {
		host := s.cfg.HostURL
		if host == "" {
			host = s.cfg.PublicURL
		}
		keeper := newCertKeeper(s.cfg.TLSCert, s.cfg.TLSKey, host)
		if _, err := keeper.GetCertificate(nil); err != nil {
			return fmt.Errorf("load TLS cert: %w", err)
		}
		srv.TLSConfig = &tls.Config{GetCertificate: keeper.GetCertificate}
		go keeper.renewLoop(ctx) // auto-renew via `tailscale cert` before expiry
		log.Printf("kunai listening on https://%s", s.cfg.Addr)
		// Certs are served from TLSConfig.GetCertificate, so the file args are empty.
		return s.keepServing(ctx, func() error { return srv.ListenAndServeTLS("", "") })
	}
	// A loopback origin is a secure context by specification, so the PWA, its
	// service worker and Web Push all work over plain HTTP here. Saying otherwise
	// (this line used to read "dev only; PWA/push need HTTPS") told people the
	// mode was broken while they were looking at it working.
	if loopbackBind(s.cfg.Addr) {
		log.Printf("kunai listening on http://%s (local mode: this machine only)", s.cfg.Addr)
	} else {
		log.Printf("kunai listening on http://%s (no TLS: a browser will refuse to install the app from a non-loopback address)", s.cfg.Addr)
	}
	return s.keepServing(ctx, srv.ListenAndServe)
}

// mainRetry is how often a missing main address is tried again. A variable so
// a test does not wait for it.
var mainRetry = 15 * time.Second

// keepServing runs the main listener and outlives its address going missing.
//
// The main address of a tailnet install is the machine's own Tailscale IP, and
// that address exists only while the Tailscale app is up. Bound to it, kunai
// used to exit when it was not there -- Tailscale switched off, uninstalled, or
// simply not up yet at boot -- and the service manager restarted it straight
// into the same failure, for ever. That took kunai's OWN tailnet device down
// with it, since the device runs in this process: the one way in that did not
// need the machine's Tailscale was lost because the machine's Tailscale was
// gone. So an address that does not exist (EADDRNOTAVAIL, on Linux and macOS
// alike) is not fatal any more. kunai goes on serving on localhost and on its
// own device, says so once, and tries the address again, so it is picked back
// up the moment Tailscale returns. Every other bind failure -- a port somebody
// else holds above all -- is still fatal and still explained, because retrying
// cannot fix it and a quiet degraded kunai would hide it.
func (s *Server) keepServing(ctx context.Context, serve func() error) error {
	said := false
	for {
		err := serve()
		if ctx.Err() != nil || !errors.Is(err, syscall.EADDRNOTAVAIL) {
			return s.explainBind(err)
		}
		if !said {
			said = true
			also := ""
			if s.node != nil {
				also = " and on its own tailnet device"
			}
			log.Printf("this machine's address %s is not available (is Tailscale off?); kunai is still serving on localhost%s, and will take the address back when it returns", s.cfg.Addr, also)
		}
		select {
		case <-ctx.Done():
			return nil
		case <-time.After(mainRetry):
		}
	}
}

// explainBind turns "address already in use" into the sentence that says who has
// the port and how to get it back, when kunai can tell. See
// diagnoseBindConflict: the case worth naming is a Funnel mapping that outlived
// the share that made it, which holds the port for good and which kunai cannot
// clear itself because it never stays up long enough to be asked.
func (s *Server) explainBind(err error) error {
	if why := s.diagnoseBindConflict(err); why != "" {
		return fmt.Errorf("%w\n  %s", err, why)
	}
	return err
}

// --- REST handlers ---

func (s *Server) handleListSessions(w http.ResponseWriter, r *http.Request) {
	metas := s.mgr.List()
	s.worktrees.tagRepos(metas)
	s.tagReviewRepos(metas)
	s.tagDelegates(metas)
	if s.sessionMeta != nil {
		mergeMeta(metas, s.sessionMeta.all())
	}
	writeJSON(w, http.StatusOK, metas)
}

func (s *Server) handleCreateSession(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Cwd    string `json:"cwd"`
		Title  string `json:"title"`
		Model  string `json:"model"`
		Effort string `json:"effort"`
		Resume string `json:"resume"`
		CLI    string `json:"cli"` // which Claude account; empty = the default
		// Worktree, when set, is the path of a worktree created earlier by
		// POST /api/worktrees. It becomes the session's cwd, which is the whole
		// isolation mechanism: nothing else about the session changes.
		Worktree string `json:"worktree"`
		// Mode is the permission mode to spawn in; empty takes the default. It
		// belongs at create rather than only on the live session because the CLI
		// applies it as a spawn flag: sent afterwards it arrives too late to
		// govern the first tool call, which for an unattended start is the one
		// that matters.
		Mode string `json:"mode"`
		// ProviderModel is the upstream model to run, when CLI names a provider
		// rather than a Claude account. It is separate from Model because the two
		// are different things: Model is a Claude tier the CLI resolves, while
		// this is a real upstream model id that has to be baked into the spawn env
		// before the process starts. Ignored for a Claude account, which has no
		// such mapping.
		ProviderModel string `json:"provider_model"`
		// CheckElsewhere asks the server to refuse a resume, with a 409 that
		// says why, when the conversation is open in another `claude` process
		// right now (elsewhere.go). Opt-in, so an app that does not know to
		// offer the choice is never refused.
		CheckElsewhere bool `json:"check_elsewhere"`
		// IgnoreElsewhere is "open anyway": resume even though another process
		// has it, and do not raise the in-session warning for that process.
		IgnoreElsewhere bool `json:"ignore_elsewhere"`
		// Fork continues the Resume conversation as a copy under a new id, so
		// the original transcript is never written by this session.
		Fork bool `json:"fork"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		writeErr(w, http.StatusBadRequest, "invalid body")
		return
	}
	if req.Fork && req.Resume == "" {
		writeErr(w, http.StatusBadRequest, "a copy needs a conversation to copy")
		return
	}
	if req.Model == "" {
		req.Model = s.model()
	}
	if req.Effort == "" {
		req.Effort = s.effort()
	}
	// Session start blocks on the CLI init handshake; give it room.
	ctx, cancel := context.WithTimeout(r.Context(), 45*time.Second)
	defer cancel()
	// A provider with no working login is refused here, while nothing has
	// started: a session that spawns anyway answers its first prompt with an
	// error that reads like the model's, which is no way to learn you are
	// signed out.
	if s.isProviderName(req.CLI) {
		if why := s.providerLoginRefusal(ctx, req.CLI); why != "" {
			writeErr(w, http.StatusConflict, why)
			return
		}
	}
	// Pin the provider's model before the profile is compiled, since the model is
	// carried in the spawn env: chosen after resolveCLI it would be saved for next
	// time but not applied to the session that asked for it.
	if m := strings.TrimSpace(req.ProviderModel); m != "" {
		if p := s.providerNamed(req.CLI); p != nil {
			s.pinProviderModel(p, m)
		}
	}
	cli := s.prepareCodexProfile(ctx, s.resolveCLI(req.CLI))
	// A CLI that is not there is refused here, while the person is still
	// looking at the box they typed into. Spawned anyway, it fails in the
	// background before any client has attached, the session ends, and the
	// app opens onto an empty conversation marked Ended with nothing saying
	// why: exactly what a first run on a machine without Claude Code saw.
	if why := missingCLI(cli.Bin); why != "" {
		writeErr(w, http.StatusConflict, why)
		return
	}
	opts := session.CreateOptions{
		Cwd: req.Cwd, Title: req.Title, Model: req.Model, Effort: req.Effort, Resume: req.Resume,
		CLIName: cli.Name, Bin: cli.Bin, Env: cli.effectiveEnv(),
	}
	if req.Worktree != "" {
		if err := s.applyWorktree(ctx, &opts, req.Worktree); err != nil {
			writeErr(w, http.StatusBadRequest, err.Error())
			return
		}
	}
	if isProxyProfile(cli) {
		// Provider sessions deliberately use their own default. It currently matches
		// the normal Auto default, but keeping the branch means provider-specific
		// safety-mode policy stays one constant instead of leaking into create/resume.
		opts.Mode = session.ProviderPermissionMode
	}
	// An explicit choice beats both defaults. This is what lets a worktree be
	// started in acceptEdits from the app: an unattended agent that stops on its
	// first file write has not started at all. An unrecognised mode is ignored
	// rather than refused, so a newer client cannot fail a create on an older
	// server over a field that only ever chooses a default.
	if m := session.ValidPermissionMode(req.Mode); m != "" {
		opts.Mode = m
	}
	if req.Resume != "" {
		// Replay the prior conversation into the buffer so the client doesn't
		// open onto an empty transcript, and seed the context meter from the
		// transcript so it reflects the real fill before the next turn. Read from
		// the chosen account's config dir, so a work session seeds from its own
		// transcript, not the default account's.
		dir := cli.configDir()
		opts.Seed, opts.HistBefore = loadTranscriptSeed(dir, req.Resume)
		opts.ContextTokens, opts.Overhead = loadTranscriptContextTokens(dir, req.Resume)
	}
	var ignore []dualwrite.Holder
	switch {
	case req.Fork:
		// A copy branches from the newest message, which is the other
		// process's side: that is the conversation the person was looking at.
		// HistBefore is dropped because it is a byte offset into the ORIGINAL
		// file, and older pages are read by the copy's own id.
		opts.ForkFrom, opts.Resume, opts.HistBefore = req.Resume, "", 0
	case req.Resume != "" && (req.CheckElsewhere || req.IgnoreElsewhere):
		if _, live := s.mgr.Get(req.Resume); !live {
			e, at, hs := s.openElsewhere(cli.configDir(), req.Resume)
			if e != nil && req.CheckElsewhere && !req.IgnoreElsewhere {
				if !at.IsZero() {
					e.AgoMS = time.Since(at).Milliseconds()
				}
				writeJSON(w, http.StatusConflict, map[string]any{
					"error":     elsewhereSentence(e),
					"elsewhere": e,
				})
				return
			}
			ignore = hs
		}
	}
	sess, err := s.mgr.Create(ctx, opts)
	if err != nil {
		writeErr(w, http.StatusBadRequest, err.Error())
		return
	}
	s.armSession(sess)
	if len(ignore) > 0 {
		s.watchSession(sess, ignore)
	}
	writeJSON(w, http.StatusCreated, sess.Meta())
}

// elsewhereSentence is the refusal as a person reads it, for a client that
// shows the error text and nothing else.
func elsewhereSentence(e *session.Elsewhere) string {
	if e.Terminal {
		return "This conversation is open in a terminal. Close it there, or open a copy."
	}
	return "This conversation is open in another Claude Code process. Close it there, or open a copy."
}

func (s *Server) handlePushKey(w http.ResponseWriter, r *http.Request) {
	if s.push == nil {
		writeErr(w, http.StatusNotFound, "push disabled")
		return
	}
	writeJSON(w, http.StatusOK, map[string]string{"key": s.push.PublicKey()})
}

func (s *Server) handlePushSubscribe(w http.ResponseWriter, r *http.Request) {
	if s.push == nil {
		writeErr(w, http.StatusNotFound, "push disabled")
		return
	}
	var sub webpush.Subscription
	if err := json.NewDecoder(r.Body).Decode(&sub); err != nil || sub.Endpoint == "" {
		writeErr(w, http.StatusBadRequest, "invalid subscription")
		return
	}
	s.push.Subscribe(&sub)
	w.WriteHeader(http.StatusNoContent)
}

func (s *Server) handlePushUnsubscribe(w http.ResponseWriter, r *http.Request) {
	if s.push == nil {
		writeErr(w, http.StatusNotFound, "push disabled")
		return
	}
	var body struct {
		Endpoint string `json:"endpoint"`
	}
	if err := json.NewDecoder(r.Body).Decode(&body); err != nil || body.Endpoint == "" {
		writeErr(w, http.StatusBadRequest, "invalid endpoint")
		return
	}
	s.push.Unsubscribe(body.Endpoint)
	w.WriteHeader(http.StatusNoContent)
}

func (s *Server) handleCloseSession(w http.ResponseWriter, r *http.Request) {
	id := r.PathValue("id")
	s.mgr.Close(id)
	s.forgetSession(id)
	w.WriteHeader(http.StatusNoContent)
}

// forgetSession drops what the server keeps beside a session that has ended:
// its checkpoint tracking, its forwarded ports and its share link. Shared by
// closing a session and by continuing one as a copy, which ends the original.
func (s *Server) forgetSession(id string) {
	if s.checkpoints != nil {
		s.checkpoints.forget(id) // the shadow refs remain for git GC; drop the tracking
	}
	// A forwarded port must not outlive the session either. The dev server behind
	// it dies with the agent, so what is left is an open port on the tailnet
	// answering nothing, which is untidy at best and misleading at worst.
	s.previews.closeSession(id)
	// A share must not outlive the session it points at. Left behind, it is a
	// public link to a conversation that no longer exists, and worse, to an id
	// that could later be reused by another one.
	if s.shares != nil {
		if _, had := s.shares.RevokeSession(id); had {
			logShare("session %s ended, so its link was revoked", id)
		}
	}
}

// handleSetEffort relaunches a live session at a new reasoning effort. Effort is
// a spawn-time CLI flag, so the session is closed and re-created with --resume;
// the conversation is replayed from the transcript. The id is unchanged.
func (s *Server) handleSetEffort(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Effort string `json:"effort"`
	}
	if err := json.NewDecoder(r.Body).Decode(&req); err != nil {
		writeErr(w, http.StatusBadRequest, "invalid body")
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 45*time.Second)
	defer cancel()
	sess, err := s.mgr.RestartWithEffort(ctx, r.PathValue("id"), req.Effort, loadTranscriptTurns)
	if err != nil {
		writeErr(w, http.StatusBadRequest, err.Error())
		return
	}
	s.armSession(sess)
	writeJSON(w, http.StatusOK, sess.Meta())
}

func (s *Server) handleBrowse(w http.ResponseWriter, r *http.Request) {
	listing, err := fsbrowse.List(r.URL.Query().Get("path"))
	if err != nil {
		writeErr(w, http.StatusBadRequest, err.Error())
		return
	}
	writeJSON(w, http.StatusOK, listing)
}

// folderIndexTTL is how long a walk of the home folder is answered as is. A
// minute: long enough that opening the picker twice walks once, short enough
// that a folder made a moment ago turns up the next time it is opened.
const folderIndexTTL = time.Minute

// folderIndexWait is the longest a request waits on a cold walk before it is
// answered with what the walk has found so far (partial: true). Measured on a
// real home tree, a cold walk takes about 100ms, so this is usually the whole
// index, and a slow disk costs a short list rather than a dialog that hangs.
const folderIndexWait = 400 * time.Millisecond

// handleBrowseIndex answers with every folder under the home directory a few
// levels deep (fsbrowse.Walk has the bounds), so the picker can search where a
// session starts rather than walk there. A separate route rather than a mode of
// /api/browse because the two have different lives: a listing is one directory
// read now, the index is a cached background walk, and the picker filters it on
// every keystroke locally, which is what makes typing instant against a machine
// across the tailnet. It reaches nothing /api/browse does not already list.
func (s *Server) handleBrowseIndex(w http.ResponseWriter, r *http.Request) {
	if s.folders == nil {
		writeErr(w, http.StatusServiceUnavailable, "the folder index is not running")
		return
	}
	writeJSON(w, http.StatusOK, s.folders.Get(folderIndexWait))
}

// --- helpers ---

func writeJSON(w http.ResponseWriter, status int, v any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(v)
}

func writeErr(w http.ResponseWriter, status int, msg string) {
	writeJSON(w, status, map[string]string{"error": msg})
}

func parseSince(r *http.Request) uint64 {
	n, _ := strconv.ParseUint(r.URL.Query().Get("since"), 10, 64)
	return n
}

func logRequests(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		next.ServeHTTP(w, r)
	})
}
