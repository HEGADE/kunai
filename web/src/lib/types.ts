// Wire types mirroring the Go server's internal/session protocol.

export type SessionState = 'starting' | 'idle' | 'running' | 'awaiting_permission'

export interface Stats {
  hostname: string
  os: string
  arch: string
  sessions: number
  uptime_sec: number
  load1: number
  mem_total: number
  mem_available: number
  disk_total: number
  disk_free: number
  cores: number
  claude_version: string
  kunai_version: string
  channel?: string // release channel: "nightly", else stable/omitted
  kunai_uptime_sec: number
  keep_awake: boolean
  keep_awake_supported: boolean
  cpu_temp_c: number // hottest CPU sensor in Celsius; 0 on macOS (no degrees there)
  thermal_pressure: string // macOS thermal pressure level; '' on Linux (uses degrees)
  thermal_trip: boolean // guardian is holding everything stopped after a trip
  failover?: boolean // account auto-failover opt-in on this machine
  thermal_guard: boolean // guard enabled on this machine
  thermal_soft_c: number // trip temperature
  thermal_max_hours: number // wall-clock cap on unattended work
  thermal_hard_c: number // poweroff ceiling (0 = never)
  thermal_action: string // 'sleep' | 'poweroff'
  thermal_privileged: boolean // admin grant (poweroff/lid) is actually in place
  keep_lid: boolean // lid-closed hold currently held (privileged)
  keep_lid_supported: boolean // platform can hold the lid (Phase 2)
  rate_resets?: Record<string, number> // window -> unix seconds it resets
  clis?: string[] // Claude accounts a new session can pick (first is the default)
  provider_models?: Record<string, string> // provider name -> real model, to label a provider session truthfully
  provider_context_windows?: Record<string, { model: string; window: number }> // model-tagged effective capacity
  provider_kinds?: Record<string, string> // provider name -> "codex" | "grok" | "glm" | "kimi"
  model_versions?: Record<string, string> // Claude family -> newest version the CLI can serve (opus -> "5")
  power?: PowerStatus // the battery; absent on a machine without one (no Power page, no glyph)
  power_alerts?: PowerSettings // the machine's alert policy, beside its battery
}

// One battery reading (internal/power Status). Zero/absent fields are ones the
// platform cannot provide.
export interface PowerStatus {
  level: number // 0-100
  source: 'battery' | 'ac'
  charging: boolean
  minutes_left?: number // on battery: time to empty; absent = not known yet
  minutes_to_full?: number // charging: time to full (to the limit, on Linux)
  capacity?: number // full charge as % of design ("91% of new")
  cycles?: number
  limit?: number // Linux charge limit %, read only
  adapter_w?: number // macOS adapter wattage
  condition?: string // macOS: "Normal", "Service Recommended"
}

// A machine's power alert policy (internal/power Settings, GET/PUT /api/power).
export interface PowerSettings {
  unplugged: boolean
  replugged: boolean
  low: boolean
  low_at: number // 10|15|20|25|30|40|50
  critical: boolean
  critical_at: number // 3|5|8|10, always under low_at
  stop_at_critical: boolean
  offline: boolean
  phone: boolean
  telegram: boolean
  desktop: boolean
}

// One subscription quota window's fill, read from the CLI's own /usage. A
// stream `rate_limit` event only says when a window resets and whether the last
// turn was rejected; the "how full" half only exists here.
export interface UsageWindow {
  percent: number // 0-100
  resets_at?: number // unix seconds; absent = unknown
}

// One account's quota. A missing window means the CLI did not report that limit,
// which reads as absent rather than as an empty meter. `unavailable` is the
// normal not-an-error state: logged out, on an API key, or no CLI to ask. `cli`
// names the account the numbers belong to, so a machine showing several cannot
// mislabel them.
export interface Usage {
  session?: UsageWindow // rolling 5-hour
  weekly?: UsageWindow // rolling 7-day
  fetched_at?: number
  unavailable?: string
  cli?: string
}

// A named Claude account (CLI) a machine can run sessions on.
export interface CLIProfile {
  name: string
  bin: string
  dir?: string // the account's Claude config folder (what separates two logins)
}

// A proxy-backed model source (Codex, Grok, GLM). It runs the same `claude`
// agent pointed at another endpoint; only the model behind it changes: kunai's
// own proxy for Codex and Grok, the provider's own for GLM. Mirrors the Go
// Provider struct.
export interface Provider {
  name: string
  base_url: string // ANTHROPIC_BASE_URL; blank for kunai's own proxy
  // ANTHROPIC_AUTH_TOKEN. Sent when saving, never received: the server answers
  // with has_token instead, so a pasted key does not leave the machine again.
  token?: string
  models?: Record<string, string> // slot (opus|sonnet|haiku) -> upstream model string
  kind?: string // "glm" for z.ai; read off the model for the older kinds
  has_token?: boolean
}

// A provider set up with a pasted key rather than a sign-in (GET /api/providers/kinds).
export interface ProviderKindInfo {
  id: string
  name: string
  hint: string
  base_url: string
  key_url: string
  models: string[]
  defaults: Record<string, string>
}

// The thermal safety guard's policy, mirroring the Go guardConfig.
export interface ThermalConfig {
  enabled: boolean
  soft_c: number // trip temperature in Celsius (0 = no temperature check)
  max_hours: number // stop unattended work after this long awake (0 = no cap)
  hard_c: number // poweroff ceiling (0 = never)
  action: 'sleep' | 'poweroff' // what a hard trip does
}

// --- scheduler ---

export interface Trigger {
  kind: 'at' | 'reset'
  at?: string // RFC3339 (kind === 'at')
  window?: 'five_hour' | 'seven_day' // kind === 'reset'
  offset_sec?: number
}
export interface Target {
  kind: 'new' | 'resume'
  cwd?: string
  model?: string
  effort?: string
  mode?: string
  session_id?: string
}
export interface Job {
  id: string
  name?: string
  enabled: boolean
  trigger: Trigger
  rearm: boolean
  target: Target
  prompt: string
  last_run?: string
  last_status?: string
  next_fire?: string
}
export type TaggedJob = Job & { machineId: string }

export interface Meta {
  // pending_cli: an account switch asked for mid-turn, waiting for the turn.
  pending_cli?: string
  // repo is the main checkout when cwd is a git worktree of it, filled in by the
  // server; see internal/session Meta.Repo.
  repo?: string
  // project is the checkout cwd sits inside, which is what the sidebar groups
  // by. See internal/session Meta.Project for how it differs from repo.
  project?: string
  // branch is that worktree's branch. Shown rather than the directory name,
  // which goes stale when a worktree names itself from its first prompt.
  branch?: string
  // review marks a pull-request review, so opening one renders its findings at
  // first paint instead of asking the server and showing the transcript in the
  // meantime. See internal/session Meta.Review.
  review?: boolean
  // parent is the session that delegated this one, and delegate the delegation
  // it is answering. See internal/session Meta.Parent and internal/delegate.
  parent?: string
  delegate?: DelegateTag
  id: string
  cwd: string
  model: string
  effort?: string
  cli?: string // the Claude account this session runs on
  title: string
  state: SessionState
  created_at: string
  // When the running turn began, unix milliseconds, absent when nothing runs.
  // Lets the sidebar say how long a session has been working rather than only
  // that it is: twenty seconds is thinking, twenty minutes is worth a look.
  turn_started_at?: number
  // When the last turn finished, unix milliseconds, absent until one has. The
  // other half of the attention story: compared against this device's
  // last-visited stamp to mark a session Done and unread.
  turn_ended_at?: number
  // Subagents still working. Background agents count, so an idle session can
  // report some.
  running_agents?: number
  // Parked on the snoozed shelf until this time (unix ms), with when the snooze
  // was set. Merged from the server's session-metadata store like `pinned`; the
  // client wakes the row early when the session needs its person.
  snoozed_until?: number
  snoozed_at?: number
  pinned?: boolean // user override, merged from the server's session-metadata store
  // What the sidebar groups this session under instead of its directory. A user
  // override, merged in by the server like `pinned`.
  workspace?: string
  // How many codebases this session has context for. More than one is what makes
  // it a workspace worth naming. Absent for a past session: a closed session's
  // project list went with the process.
  projects?: number
}

export interface Block {
  type: 'text' | 'tool_use' | 'thinking'
  text?: string
  id?: string
  name?: string
  input?: unknown
}

// A self-prompting run. Mirrors session.LoopStatus: the server owns every number
// here, so a client that was away renders the whole thing without its own tally.
// 'seam' is a lap replayed from a transcript, not a loop that is running now.
export type LoopState = 'running' | 'done' | 'stopped' | 'exhausted' | 'failed' | 'seam'

export interface LoopStatus {
  state: LoopState
  prompt: string
  promise?: string
  iteration: number
  max_iters: number
  spent_usd: number
  max_usd: number
  reason?: string
}

// What starts a loop. The server clamps every limit, so these are requests.
export interface LoopConfig {
  prompt: string
  promise?: string
  max_iters: number
  max_usd: number
}

// OlderTurns is one reverse-scroll page: turns older than the requested cursor as
// app events, plus the next older cursor (0 = start of transcript reached).
export interface OlderTurns {
  events: AppEvent[]
  older: number
}

// One subagent on the board. Mirrors session.AgentInfo.
export interface AgentInfo {
  id: string
  tool_use_id?: string
  // What it was asked to do.
  title: string
  // What it is doing now, in the CLI's own words.
  activity?: string
  kind?: string
  background?: boolean
  // 1 for an agent the main agent started, 2 for one that agent started.
  depth?: number
  tools?: number
  tokens?: number
  // Measured on the server when sent; the client adds only time since receipt.
  elapsed_ms: number
  // When the board first heard of it (unix ms, the server's clock).
  started_at?: number
  running: boolean
  status?: string
}

export interface AppEvent {
  seq: number
  t:
    | 'hello'
    | 'agents'
    | 'user'
    | 'delta'
    | 'thinking'
    | 'assistant'
    | 'permission'
    | 'permission_resolved'
    | 'tool_result'
    | 'compact'
    | 'loop'
    | 'mode'
    | 'queued'
    | 'unqueued'
    | 'project'
    | 'result'
    | 'state'
    | 'error'
    | 'rate_limit'
    | 'failover'
    | 'account_pending'
    | 'elsewhere'
  // hello
  id?: string
  // hello: identifies the process behind id, and changes on every respawn (an
  // effort change, an account switch, auto-failover). A different epoch means the
  // event numbering restarted, so a client holding a last-seen seq must reset it
  // or it will treat the entire new conversation as already applied.
  epoch?: string
  cwd?: string
  model?: string
  title?: string
  state?: SessionState
  mode?: string
  effort?: string
  cli?: string // which Claude account this session runs on
  high_seq?: number
  // hello: when the running turn began (unix ms), so an attach mid-turn shows
  // the real elapsed time instead of starting the clock at the attach.
  turn_started_at?: number
  // hello: transcript byte offset older-than-seed history begins before (reverse
  // scroll cursor); 0/absent means nothing older to page in.
  hist_before?: number
  pending?: AppEvent[]
  queued?: AppEvent[]
  // hello: every codebase this session has context for
  projects?: ProjectInfo[]
  // project: a codebase just added
  project?: ProjectInfo
  // hello / loop: the session's self-prompting run, whole, on every change
  loop?: LoopStatus
  // queued / unqueued: a prompt parked until the running turn ends
  queue_id?: string
  // queued: re-announced with steer once Send now has handed it to the running
  // turn (it can no longer be cancelled). user: that message, read mid-turn.
  steer?: boolean
  // delta / thinking / user / error
  text?: string
  message?: string
  // error: where the fix lives ('accounts' is the account list)
  fix?: string
  // user / queued / permission: set to 'guest' when somebody holding a share link
  // caused this, and absent when the owner did. It matters most on a permission
  // ask, where the owner is deciding whether to approve a tool call and has
  // otherwise no way to tell their own request from a visitor's.
  from?: string
  // user: what was attached to the prompt (metadata only)
  attachments?: Attachment[]
  // assistant
  blocks?: Block[]
  // permission
  request_id?: string
  tool_name?: string
  tool_use_id?: string
  input?: unknown
  perm_title?: string
  description?: string
  suggestions?: unknown
  behavior?: 'allow' | 'deny'
  // hello / assistant: context-window occupancy from the newest model call.
  // compact: the occupancy left after the summary replaced the conversation.
  context_tokens?: number
  // compact: what the window held before, and what triggered the summary. The
  // summary text is never sent — it is the model's context, not a message.
  pre_tokens?: number
  // compact: the raw conversation-only size the CLI reported (context_tokens adds
  // the resident overhead back for the meter). The divider shows this so it matches
  // Claude's own /compact banner.
  post_tokens?: number
  trigger?: string
  // result
  // failover (and hello): 'deciding' while auto-failover looks for an account
  // with headroom, 'ended' when it gives up without moving the session (message
  // says why). A successful move replaces the session, so the new hello reports
  // the new account rather than announcing it here.
  failover_state?: string
  // account_pending (and hello): the account this session moves to once it has
  // finished what it is doing; absent when no move waits. Moving respawns the
  // process, which would cut the running turn off, so a mid-turn switch waits.
  pending_cli?: string
  // elsewhere (and hello): the conversation is also open in another claude
  // process, so the session holds its prompts. Absent on an 'elsewhere' event
  // means the hold was released. Mirrors session.Elsewhere.
  elsewhere?: Elsewhere
  is_error?: boolean
  duration_ms?: number
  tokens?: number
  // result: the turn's token split (new = read fresh, cached = context re-read)
  new_tokens?: number
  cached_tokens?: number
  output_tokens?: number
  cost_usd?: number
  // tool_result (tool_use_id + is_error reused)
  content?: string
  truncated?: boolean

  // Set on assistant/delta/thinking/tool_result produced INSIDE a subagent: the id
  // of the Agent tool call that spawned it, so its work renders under that card
  // instead of looking like the main agent's own.
  parent_tool_use_id?: string
  // nested assistant: when it arrived (unix ms, the server's clock), measured
  // against AgentInfo.started_at. Its context_tokens is the subagent's window.
  at?: number
  // agents (and hello): the whole subagent board. Absent on an "agents" event
  // means the board is empty. Never replayed, so hello is the only way a client
  // attaching mid-run learns it.
  agents?: AgentInfo[]
  // rate_limit
  window?: string
  resets_at?: number
  limit_status?: string
}

// A tool's output, correlated to its tool_use block by id.
export interface ToolResult {
  content: string
  isError: boolean
  truncated: boolean
}

// A codebase the session has context for. Metadata only: nothing in it has been
// read, and the model reaches the files by path when it needs them.
export interface Lang {
  name: string
  files: number
}
export interface ProjectInfo {
  name: string
  path: string
  branch?: string
  remote?: string
  langs?: Lang[]
  dirs?: string[]
  docs?: string[]
  build?: string[]
  files?: number
}

export interface Attachment {
  id: string
  name: string
  media_type: string
  // What the server had to do to make it sendable ("resized"), when it did.
  // Said rather than done quietly: these are not the bytes that were handed
  // over, and somebody sending a screenshot to be read closely should know it
  // was scaled. See internal/imageprep.
  note?: string
}

export type PermissionMode = 'default' | 'acceptEdits' | 'auto' | 'plan' | 'bypassPermissions'

export type Command =
  // now: while a turn runs, hand it to that turn instead of queueing behind it
  | { t: 'prompt'; text: string; attachments?: Attachment[]; now?: boolean }
  | {
      t: 'permission'
      request_id: string
      behavior: 'allow' | 'deny'
      always?: boolean
      answers?: Record<string, string> // AskUserQuestion: question text -> answer
    }
  | { t: 'interrupt' }
  | { t: 'set_model'; model: string }
  | { t: 'set_mode'; mode: PermissionMode }
  | { t: 'cancel_queued'; queue_id: string }
  | { t: 'send_now'; queue_id: string }
  | { t: 'add_project'; path: string }
  | { t: 'start_loop'; loop: LoopConfig }
  | { t: 'stop_loop' }

export interface HistoryEntry {
  id: string
  cwd: string
  title: string
  cli?: string // the Claude account this session belongs to (reopen on it)
  mtime: string
  pinned?: boolean // user override, merged from the server's session-metadata store
  workspace?: string // user-set group; a closed session has no project list to infer one
  repo?: string // the main checkout, when cwd is a git worktree of it
  // project is the codebase this session belongs to when that is not the folder
  // it was launched from: the checkout containing cwd, or the one its transcript
  // says the work went into. See projectDir in internal/server/history.go.
  project?: string
  branch?: string // that worktree's branch, which outlives its directory name
  review?: boolean // a past pull-request review, which reopens on its findings
  snoozed_until?: number // parked on the snoozed shelf until this time (unix ms)
  snoozed_at?: number // when the snooze was set
  cwd_gone?: boolean // the folder it ran in no longer exists (a probe's temp dir, usually)
  parent?: string // the session that delegated this one
  delegate?: DelegateTag
}

// DelegateTag mirrors internal/session DelegateTag: which tool call started a
// delegated session, on what, and how it is going.
export interface DelegateTag {
  tool_use_id?: string
  account: string
  kind?: string // claude | codex | grok | glm | kimi
  model?: string
  mode: 'read' | 'edit'
  branch?: string
  state: 'running' | 'done' | 'failed' | 'stopped'
}

// Delegation is one row of GET /api/delegations.
export interface Delegation extends DelegateTag {
  id: string
  parent: string
  started_at: number
  ended_at?: number
  cost_usd?: number
}

// --- multi-machine ---

// MachineInfo is the wire shape the hub serves at GET /api/machines. `url` is
// the machine's tailnet origin; the client talks to it directly (REST + WS).
export interface MachineInfo {
  id: string // short stable slug (first FQDN label)
  label: string
  url: string // origin, no trailing slash; '' means "this machine" (hub)
  self: boolean
  // What the hub knows right now (machines.go): online only from a fresh
  // tailscale scan whose probe answered, offline when tailscale says so.
  reach?: 'online' | 'offline' | 'unknown'
}

// Machine is the client-side runtime view: registry info + liveness/probe state.
export interface Machine extends MachineInfo {
  online: boolean
  stats: Stats | null
  // Whether a poll has answered either way yet: a peer that has never been
  // asked is "checking", not "offline", and the sidebar says which.
  checked?: boolean
}

// Sessions and history are tagged client-side with the machine they came from.
// The wire types stay pure; the tag is added at fetch time.
export type TaggedMeta = Meta & { machineId: string }
export type TaggedHistoryEntry = HistoryEntry & { machineId: string }

export interface DirEntry {
  name: string
  dir: boolean
  path: string
}

export interface Listing {
  path: string
  parent: string
  entries: DirEntry[]
}

// One Claude account on a machine, for the Accounts screen.
export interface AccountInfo {
  name: string
  default: boolean
  ready: boolean
}

// A channel is a way to reach kunai other than this app: Telegram today, Slack
// next. Mirrors internal/server/channels.go, so a new channel is a new entry
// rather than a new screen.
export interface ChannelPerson {
  id: string
  name?: string
  username?: string
}

export interface ChannelRequest {
  code: string
  name?: string
  username?: string
  asked_at: number
}

export interface ChannelInfo {
  id: string
  name: string
  available: boolean // false for a channel that is listed but not built yet
  connected: boolean
  has_secret: boolean // a token is stored; the token itself is never sent back
  people: ChannelPerson[]
  waiting: ChannelRequest[]
  detail: boolean // send tool inputs and outputs, off by default
  help?: string
}

// --- Sharing -----------------------------------------------------------------
// Mirrors internal/share.Share plus the two fields the server adds when it hands
// one to the owner. Kept in step with the Go by hand, like the rest of the wire.

export type ShareTier = 'view' | 'ask' | 'work'

export interface ShareGuest {
  device: string
  name?: string
  paired_at: number
}

export interface SharePending {
  code: string
  device: string
  name?: string
  asked_at: number
}

export interface ShareDetail {
  ToolInputs: boolean
  ToolOutputs: boolean
}

export interface Share {
  token: string
  session_id: string
  title?: string
  tier: ShareTier
  mode?: string
  detail: ShareDetail
  from_seq?: number
  roots?: string[]
  expires_at: number
  guest?: ShareGuest
  pending?: SharePending
  turns: number
  max_turns?: number
  created_at: number
  // Added by the server: the link itself, and whether Funnel is actually
  // serving it. A link nobody outside can open should say so rather than look
  // fine and fail for the guest.
  url: string
  reachable: boolean
}

// FunnelState is what the owner needs to decide whether to open a public port.
export interface FunnelState {
  available: boolean // the tailscale CLI could be asked at all
  port?: number // the public port serving the share gate, absent if none
  free: number[] | null // funnel ports not already serving something else
  in_use?: Record<string, string> // taken port -> what it currently points at
  error?: string
}

// Elsewhere is another `claude` process with the same conversation open
// (internal/session/elsewhere.go). ago_ms is measured on the server when it was
// sent, so a client adds only the time since it received it.
export interface Elsewhere {
  terminal?: boolean
  pid?: number
  ago_ms?: number
}
