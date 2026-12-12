<script lang="ts">
  import { app, type StartSpec } from '../lib/app.svelte'
  import { enablePush, pushState } from '../lib/push'
  import type { TaggedHistoryEntry, TaggedMeta } from '../lib/types'
  import { groupLabel, groupStartTarget } from '../lib/grouping'
  import {
    tree as buildTree,
    looksLikeLaptop,
    squareFor,
    RECENT_MAX,
    OTHER,
    isOther,
    type Folder,
    type MachineIn,
    type Overrides,
    type Reach,
    type Row as TreeRow,
    type TreeItem,
  } from '../lib/sidebarTree'
  import { agentsLabel } from '../lib/agents'
  import { shortAgo } from '../lib/reltime'
  import { isAwaiting, isUnreadDone, isWorking, needsAttention, recedes, summarise, workedFor } from '../lib/sidebar'
  import { isSnoozed, isWoke, snoozeIn } from '../lib/snooze'
  import { visited } from '../lib/visited.svelte'
  import { markFor } from '../lib/providerMarks'
  import { isGitRepo } from '../lib/worktrees'
  import { nestDelegates } from '../lib/delegate'
  import { updateAvailable } from '../lib/update'
  import { fetchQuery, keys, peek, SLOW_TTL, USAGE_TTL } from '../lib/query.svelte'
  import { usage } from '../lib/api'
  import { tick, type Snippet } from 'svelte'
  import ThemeToggle from './ThemeToggle.svelte'
  import Home from './Home.svelte'
  import SessionMenu from './SessionMenu.svelte'
  import UpdateNudge from './UpdateNudge.svelte'
  import WorktreeStart from './WorktreeStart.svelte'
  import Hint from './Hint.svelte'
  import SettingsTree from './SettingsTree.svelte'

  // The nightly channel gets a night-sky header, so you can tell a nightly build
  // from a stable one at a glance. This is the one place the "no gradients" rule
  // is broken, and only when the build serving the app is nightly.
  const nightly = $derived(app.isNightly)

  // Every machine running an older build than the release channel offers. Read
  // across the whole fleet rather than for one selected machine: the sidebar is
  // not scoped to a machine, and a peer being a release behind is exactly the
  // thing nobody would go looking for.
  const outdatedMachines = $derived(
    app.machines.filter((m) =>
      updateAvailable(m.stats?.kunai_version, app.latestVersion, m.stats?.channel),
    ),
  )

  let notif = $state(pushState())
  let notifHint = $state('')
  let resuming = $state('')
  let q = $state('')

  const query = $derived(q.trim().toLowerCase())
  const multi = $derived(app.machines.length > 1)
  function machineLabel(id: string): string {
    return app.machines.find((m) => m.id === id)?.label || id
  }
  const inFilter = (mid: string) => app.machineFilter === 'all' || app.machineFilter === mid
  const activeList = $derived(
    app.sessions.filter(
      (m) =>
        inFilter(m.machineId) &&
        (!query ||
          shortName(m).toLowerCase().includes(query) ||
          m.cwd.toLowerCase().includes(query) ||
          machineLabel(m.machineId).toLowerCase().includes(query)),
    ),
  )
  const recentList = $derived(
    app.history.filter(
      (h) =>
        inFilter(h.machineId) &&
        (!query ||
          h.title.toLowerCase().includes(query) ||
          h.cwd.toLowerCase().includes(query) ||
          machineLabel(h.machineId).toLowerCase().includes(query)),
    ),
  )
  // The lifecycle clock. Separate from the per-second turn clock below, which
  // only runs while something is working: snooze expiry has to be noticed on a
  // quiet sidebar too, and a half-minute beat is plenty for a shelf measured in
  // hours.
  let nowSlow = $state(Date.now())
  $effect(() => {
    const t = setInterval(() => (nowSlow = Date.now()), 30_000)
    return () => clearInterval(t)
  })

  // Snoozed rows leave the list for the shelf. The wake rule (lib/snooze.ts)
  // reads the session's state, so a live row is judged on its socket-preferred
  // state: a snoozed agent that stops to ask permission comes off the shelf on
  // the next beat, not the next poll.
  const liveSnoozeView = (m: TaggedMeta) => ({ ...m, state: app.liveState(m) })
  const isShelved = (x: TaggedMeta | TaggedHistoryEntry) =>
    'state' in x ? isSnoozed(liveSnoozeView(x as TaggedMeta), nowSlow) : isSnoozed(x, nowSlow)
  const snoozedActive = $derived(activeList.filter((m) => isShelved(m)))
  const snoozedRecent = $derived(recentList.filter((h) => isShelved(h)))
  const snoozedCount = $derived(snoozedActive.length + snoozedRecent.length)
  const activeAwake = $derived(activeList.filter((m) => !isShelved(m)))
  const recentAwake = $derived(recentList.filter((h) => !isShelved(h)))
  // Collapsed by default: the shelf's job is to be out of the way, and the
  // count in its heading already answers "is anything parked".
  let snoozeOpen = $state(false)

  // Pinned sessions rise to the top in their own section, drawn from both the
  // live list and Recent (an id is in exactly one). They keep their own kind, so
  // a pinned live session still opens and a pinned past one still resumes.
  const pinnedActive = $derived(activeAwake.filter((m) => m.pinned))
  const pinnedRecent = $derived(recentAwake.filter((h) => h.pinned))
  const hasPinned = $derived(pinnedActive.length > 0 || pinnedRecent.length > 0)
  const activeUnpinned = $derived(activeAwake.filter((m) => !m.pinned))
  const recentUnpinned = $derived(recentAwake.filter((h) => !h.pinned))
  // Sessions sit under the codebase they belong to: the directory they started
  // in, or a workspace name once that directory stops describing them. Pinned
  // stays flat, because a pin is a priority list and grouping it would bury the
  // thing you pinned. A single group needs no heading, so a one-project machine
  // looks exactly as it did before.
  // Starting a session from a group heading. Keyed by the group so one heading's
  // spinner never disables the others, and guarded because a double tap would
  // otherwise start two sessions in the same folder.
  let starting = $state<Record<string, boolean>>({})
  // Which folders can hold a worktree. Asked once per folder rather than learned
  // from a failure: finding out by failing meant the button appeared beside a
  // folder that was not a repository, and tapping it put a raw error where the
  // session list should be.
  let isRepo = $state<Record<string, boolean>>({})
  const probed = new Set<string>()
  function probeRepo(machineId: string, cwd: string) {
    const key = `${machineId}\u0000${cwd}`
    if (probed.has(key)) return
    probed.add(key)
    // Through the shared cache: `probed` only stops this asking twice within one
    // mount, and the sidebar remounts. Whether a folder is a git repository is
    // also about the slowest-changing fact in the app, so it gets the long TTL,
    // and a cached answer applies without a request at all.
    const base = app.baseForMachine(machineId)
    const cached = peek<boolean>(keys.isRepo(base, cwd))?.data
    if (cached !== undefined) {
      isRepo = { ...isRepo, [cwd]: cached }
      return
    }
    fetchQuery(keys.isRepo(base, cwd), () => isGitRepo(base, cwd), { ttl: SLOW_TTL }).then((ok) => {
      isRepo = { ...isRepo, [cwd]: ok }
    })
  }

  // Which heading's worktree dialog is open. A worktree exists to hold a piece
  // of work, so it asks what that work is, which branch to cut from and how to
  // run it; all of that was being decided for you before.
  let wtPanel = $state<{ key: string; machineId: string; cwd: string } | null>(null)

  function openWorktree(key: string, target: { machineId: string; cwd: string }) {
    wtPanel = { key, machineId: target.machineId, cwd: target.cwd }
  }

  // One entry point for both heading buttons. A prompt means the dialog was
  // used, so the session opens with the work already sent; without one this is
  // the plus button's one tap into an empty session, which is deliberately still
  // a single tap.
  async function startInGroup(
    key: string,
    machineId: string,
    cwd: string,
    spec: StartSpec = {},
    prompt = '',
  ) {
    if (starting[key]) return
    starting = { ...starting, [key]: true }
    try {
      if (prompt) await app.startWork(machineId, cwd, prompt, spec)
      else await app.quickStart(machineId, cwd, spec)
    } catch {
      // Both have already reported it; nothing to add here.
    } finally {
      const next = { ...starting }
      delete next[key]
      starting = next
    }
  }

  // Every state read in this file goes through the app's liveState, which prefers
  // an open session's own socket over the polled list. Reading Meta.state
  // directly is how the folder summary came to announce "1 working" on a session
  // that had already stopped to ask a question: the list is refreshed on a slow
  // beat by design, because a live session is supposed to report itself.
  const stateful = (m: TaggedMeta) => ({ state: app.liveState(m) })

  // The clock behind every "working 17s". One timer for the whole list, not one
  // per row, and it only runs while something is actually working: a sidebar
  // full of finished sessions should not be waking the tab once a second to
  // recompute durations that are not being shown.
  let now = $state(Date.now())
  $effect(() => {
    if (!app.busy) return
    const t = setInterval(() => (now = Date.now()), 1000)
    now = Date.now()
    return () => clearInterval(t)
  })

  // What was opened or closed by hand, remembered across reloads: a folder you
  // closed because you are not working in it today stays closed tomorrow, and
  // one you opened stays open past its week. Everything else follows the
  // tree's defaults (lib/sidebarTree.ts).
  const FOLDS_KEY = 'kunai-sb-folds'
  let folds = $state<Overrides>(readFolds())
  function readFolds(): Overrides {
    try {
      const raw = localStorage.getItem(FOLDS_KEY)
      const o = raw ? JSON.parse(raw) : {}
      return o && typeof o === 'object' ? (o as Overrides) : {}
    } catch {
      return {}
    }
  }
  function setFold(key: string, open: boolean) {
    folds = { ...folds, [key]: open }
    try {
      localStorage.setItem(FOLDS_KEY, JSON.stringify(folds))
    } catch {
      // A browser refusing storage costs the memory of the choice, not the choice.
    }
  }
  // Folders opened past their newest few, for this visit.
  let showAll = $state<Set<string>>(new Set())
  function toggleShowAll(key: string) {
    const next = new Set(showAll)
    if (!next.delete(key)) next.add(key)
    showAll = next
  }
  // Clearing a folder: the past sessions in it, and only those.
  //
  // Armed rather than immediate, like the session Close button, because this
  // deletes several conversations and their transcripts at once and nothing puts
  // them back. Armed state is the folder's key rather than a boolean, so opening
  // one folder's confirmation disarms any other: two armed trash buttons on
  // screen is two ways to delete the wrong one.
  let armedGroup = $state('')
  let armTimer: ReturnType<typeof setTimeout> | undefined
  const pastOf = (g: { items: Item[] }) =>
    g.items.filter((it) => it.kind === 'recent').map((it) => (it as Item & { kind: 'recent' }).h)
  const liveCountOf = (g: { items: Item[] }) =>
    g.items.filter((it) => it.kind === 'live').length

  async function clearGroup(group: Folder<Item>) {
    const { key, label } = group
    if (armedGroup !== key) {
      armedGroup = key
      clearTimeout(armTimer)
      armTimer = setTimeout(() => (armedGroup = ''), 3000)
      return
    }
    clearTimeout(armTimer)
    armedGroup = ''
    const rows = pastOf(group)
    // Sequential rather than a fan-out: this is a handful of small deletes on one
    // machine, and doing them one at a time means a failure halfway leaves a list
    // that still matches what is on disk rather than a partial guess.
    for (const h of rows) {
      try {
        await app.deleteSession(h.machineId, h.id)
      } catch (e) {
        app.actionError = `Could not clear ${label}: ${(e as Error).message}`
        return
      }
    }
  }

  // Time is only shown for a session that is not running: a live one has
  // something better to say about itself. Live sessions carry no mtime anyway.
  const staleHours = 24
  const isStale = (iso: string) => {
    const t = new Date(iso).getTime()
    return !!t && Date.now() - t > staleHours * 3600_000
  }

  // What to call a worktree session: its branch, minus the kunai/ prefix. The
  // branch rather than the directory, because a worktree that names itself from
  // its first prompt renames the branch and leaves the directory alone.
  const wtName = (m: { branch?: string; cwd: string }) =>
    (m.branch ?? '').replace(/^kunai\//, '') ||
    m.cwd.replace(/\/+$/, '').split('/').slice(-1)[0]

  // One list, grouped by folder, live and past together.
  //
  // There used to be an Active section above Recent, which meant a session moved
  // out of its project the moment it started running and back again when it
  // stopped. That is exactly backwards for worktrees: you start three agents on
  // one repository precisely so you can watch them side by side, and the sidebar
  // was scattering them the moment they had anything to show. A folder is where
  // its work lives whatever state that work is in, and the presence dot on each
  // row already says which ones are running.
  //
  // Live rows are listed before past ones, and since groupSessions preserves the
  // order it is given, that also floats the folders with something running to the
  // top for free.
  type Row =
    | { kind: 'live'; m: TaggedMeta }
    | { kind: 'recent'; h: TaggedHistoryEntry }
  // The grouping fields are lifted onto the row because groupSessions groups by
  // what an item says about itself, and it must not have to know which of the two
  // shapes it is holding.
  type GroupedRow = Row & {
    machineId: string
    cwd: string
    workspace?: string
    projects?: number
    repo?: string
    project?: string
  }
  const rowId = (r: Row) => (r.kind === 'live' ? r.m.id : r.h.id)
  const rowKey = (r: Row & { machineId: string }) => ({
    machineId: r.machineId,
    id: rowId(r),
    parent: r.kind === 'live' ? r.m.parent : r.h.parent,
  })
  // The tree (lib/sidebarTree.ts, the desktop app's rules): machine > folder >
  // session. Each folder shows its newest few with the rest one click away
  // inside it, folders fold by recency, and everything older than RECENT_MAX
  // is in All sessions. A session whose folder is gone was a probe (a test's
  // temp dir) and is not shown; a pin is somebody's choice and stays.
  type Item = GroupedRow & TreeItem
  const items = $derived<Item[]>([
    ...activeUnpinned.map((m) => {
      const st = stateful(m)
      const working = isWorking(st) || isAwaiting(st) || app.liveAgents(m) > 0
      return {
        kind: 'live' as const,
        m,
        machineId: m.machineId,
        cwd: m.cwd,
        workspace: m.workspace,
        projects: m.projects,
        repo: m.repo,
        project: m.project,
        live: true,
        working,
        awaiting: isAwaiting(st),
        touched: nowSlow,
      }
    }),
    ...recentUnpinned
      .filter((h) => !h.cwd_gone)
      .slice(0, RECENT_MAX)
      .map((h) => ({
        kind: 'recent' as const,
        h,
        machineId: h.machineId,
        cwd: h.cwd,
        workspace: h.workspace,
        repo: h.repo,
        project: h.project,
        live: false,
        working: false,
        awaiting: false,
        touched: Date.parse(h.mtime) || 0,
      })),
  ])
  function reachOf(m: { self?: boolean; online: boolean; checked?: boolean }): Reach {
    if (m.self || m.online) return 'online'
    return m.checked ? 'offline' : 'checking'
  }
  const treeMachines = $derived<MachineIn<Item>[]>(
    (app.machineFilter === 'all' ? app.machines : app.machines.filter((m) => m.id === app.machineFilter)).map((m) => ({
      id: m.id,
      label: m.label,
      self: !!m.self,
      reach: reachOf(m),
      laptop: looksLikeLaptop(m.label),
      items: items.filter((it) => it.machineId === m.id),
    })),
  )
  const rows = $derived<TreeRow<Item>[]>(
    buildTree(treeMachines, folds, nowSlow, {
      showAll,
      expandAll: !!query,
      arrange: (xs) => nestDelegates(xs as unknown as Item[], rowKey) as unknown as typeof xs,
    }),
  )
  // Ask about each folder as it appears, so the worktree button is only ever
  // offered where it can work. Once per folder, guarded by `probed`, so
  // re-rendering the list costs nothing.
  $effect(() => {
    for (const r of rows) {
      if (r.node.kind !== 'folder') continue
      const target = groupStartTarget(r.node.folder)
      if (target) probeRepo(target.machineId, target.cwd)
    }
  })

  // The label of the folder an item sits in, so a row can leave out what its
  // heading already says.
  const liveStatesOf = (f: Folder<Item>) =>
    f.items.filter((it) => it.kind === 'live').map((it) => stateful((it as Item & { kind: 'live' }).m))
  const folderState = (f: Folder<Item>) => summarise(liveStatesOf(f))
  const folderLabelOf = (it: Item) => (isOther(it) ? OTHER : groupLabel(it))

  // Needs you: every live session stopped to ask you something, on any
  // machine, snoozed or not (a snoozed one that asks has raised its hand).
  const needsYou = $derived(app.sessions.filter((m) => isAwaiting(stateful(m))))
  let needsOpen = $state(false)
  function onNeeds() {
    if (needsYou.length === 1) {
      app.open(needsYou[0].machineId, needsYou[0].id)
      return
    }
    needsOpen = !needsOpen
  }

  // Search: the nav item opens the field (and the machine scope beside it);
  // the field stays while it holds a query or a scope.
  let searchOpen = $state(false)
  let searchEl = $state<HTMLInputElement | null>(null)
  const searchShown = $derived(searchOpen || !!q || app.machineFilter !== 'all')
  async function onSearch() {
    if (searchShown && !q && app.machineFilter === 'all') {
      searchOpen = false
      return
    }
    searchOpen = true
    await tick()
    searchEl?.focus()
  }
  function onSearchKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      q = ''
      searchOpen = false
      searchEl?.blur()
    }
  }

  // Reviews: the pull requests live on the dashboard (PullRequests), so this
  // goes home and brings them into view. With nothing to review there (no
  // GitHub App yet), it opens the setting that would put something there.
  async function onReviews() {
    if (app.view) app.closeView()
    if (app.chat) app.back()
    app.showNew = false
    await tick()
    await new Promise((r) => requestAnimationFrame(r))
    const prs = [...document.querySelectorAll<HTMLElement>('.prs')].find((el) => el.offsetParent !== null)
    if (prs) prs.scrollIntoView({ block: 'start', behavior: 'smooth' })
    else app.openSettings('reviews')
  }

  // The account new work runs on, and how much of its 5-hour window is gone.
  const selfMachine = $derived(app.machines.find((m) => m.self) ?? app.machines[0])
  const account = $derived(selfMachine?.stats?.clis?.[0] ?? '')
  const accountName = $derived(account || 'Claude')
  let accountUsed = $state<number | null>(null)
  $effect(() => {
    const url = selfMachine?.url
    const cli = account
    if (!url) return
    let gone = false
    const load = () =>
      fetchQuery(keys.usage(url, cli), () => usage(url, cli), { ttl: USAGE_TTL })
        .then((u) => {
          if (!gone) accountUsed = u?.session ? u.session.percent : null
        })
        .catch(() => {})
    load()
    const t = setInterval(load, 60_000)
    return () => {
      gone = true
      clearInterval(t)
    }
  })
  function activeCount(mid: string): number {
    return app.sessions.filter((m) => m.machineId === mid).length
  }

  let filterOpen = $state(false)
  const currentFilter = $derived(
    app.machineFilter === 'all' ? null : app.machines.find((m) => m.id === app.machineFilter),
  )
  function pickFilter(id: string) {
    app.machineFilter = id
    filterOpen = false
  }

  async function toggleNotif() {
    if (notif === 'granted') return
    const err = await enablePush()
    notifHint = err
    notif = pushState()
    setTimeout(() => (notifHint = ''), err ? 5000 : 100)
  }

  function shortName(m: TaggedMeta): string {
    return m.title || m.cwd.replace(/\/+$/, '').split('/').slice(-1)[0] || 'session'
  }

  // The codebase this session belongs to, for the row's top line -- and ONLY
  // when the group heading directly above does not already say it.
  //
  // The reference this row was built from has no headings: it is one flat list,
  // so every row has to name its own project. kunai groups by project, so
  // repeating it put the same word twice within about twenty pixels. The line
  // still earns its place when the two genuinely differ, which is a session
  // sitting under a workspace heading somebody named by hand.
  function projectOf(m: TaggedMeta, heading: string): string {
    const base = m.repo || m.project || m.cwd
    const name = base.replace(/\/+$/, '').split('/').slice(-1)[0] || ''
    return name && name !== heading ? name : ''
  }

  // Where the work lands, when that is somewhere other than the obvious place.
  //
  // A worktree gives its branch, which is the point of the line: it is what
  // tells two agents in one repository apart, and what you would type to go and
  // look at their work. An ordinary session has no branch kunai knows about, so
  // this used to fall back to the last two path segments -- which ends in the
  // project's own folder name and so said it a THIRD time. It now returns the
  // path BELOW the project, and nothing at all when the session sits at the
  // project root, because there the row has already said everything true.
  function whereOf(m: TaggedMeta): string {
    if (m.repo && wtName(m)) return wtName(m)
    if (m.branch) return m.branch
    const root = (m.repo || m.project || '').replace(/\/+$/, '')
    const cwd = m.cwd.replace(/\/+$/, '')
    if (root && cwd.startsWith(root + '/')) return cwd.slice(root.length + 1)
    return ''
  }
  async function resume(h: TaggedHistoryEntry) {
    if (resuming) return
    // A past REVIEW opens on its findings, and opens without starting anything.
    //
    // The draft is what somebody comes back for, and it is on disk: resuming the
    // session first would spend a CLI boot to arrive at the same screen, and it
    // cannot even do that, since a review's checkout is swept when it ends and
    // the create fails on a cwd that is no longer there. The reviewer is woken
    // only if you actually ask it something. See ReviewView.
    if (h.review) {
      app.open(h.machineId, h.id)
      return
    }
    resuming = h.id
    try {
      // Asks first when the conversation is open in a terminal right now; the
      // choice renders where the composer is (see ElsewhereChoice).
      await app.resumeChecked(
        h.machineId,
        { cwd: h.cwd, resume: h.id, title: h.title, cli: h.cli }, // reopen on the account it belongs to
        (meta) => {
          app.open(h.machineId, meta.id)
          app.refresh()
        },
      )
    } catch (e) {
      notifHint = (e as Error).message
      setTimeout(() => (notifHint = ''), 5000)
    } finally {
      resuming = ''
    }
  }
</script>

{#snippet gear()}
  <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3.2" /><path d="M19.4 15a1.65 1.65 0 00.33 1.82l.06.06a2 2 0 11-2.83 2.83l-.06-.06a1.65 1.65 0 00-1.82-.33 1.65 1.65 0 00-1 1.51V21a2 2 0 01-4 0v-.09A1.65 1.65 0 009 19.4a1.65 1.65 0 00-1.82.33l-.06.06a2 2 0 11-2.83-2.83l.06-.06A1.65 1.65 0 004.6 15a1.65 1.65 0 00-1.51-1H3a2 2 0 010-4h.09A1.65 1.65 0 004.6 9a1.65 1.65 0 00-.33-1.82l-.06-.06a2 2 0 112.83-2.83l.06.06A1.65 1.65 0 009 4.6a1.65 1.65 0 001-1.51V3a2 2 0 014 0v.09a1.65 1.65 0 001 1.51 1.65 1.65 0 001.82-.33l.06-.06a2 2 0 112.83 2.83l-.06.06A1.65 1.65 0 0019.4 9a1.65 1.65 0 001.51 1H21a2 2 0 010 4h-.09a1.65 1.65 0 00-1.51 1z" /></svg>
{/snippet}

{#snippet railIcon()}
  <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2.5" /><path d="M9.5 4v16" /></svg>
{/snippet}

{#snippet brand(mark: { color: string; d: string; label: string })}
  <svg
    class="mark"
    width="12"
    height="12"
    viewBox="0 0 24 24"
    style="color:{mark.color}"
    aria-label={mark.label}><path fill="currentColor" d={mark.d} /></svg>
{/snippet}

<!-- The square that leads a session's row (the desktop's tint::status): a blue
     spinner while it works, a peach bell while it waits for you, a grey dot
     when it rests. A past session gets the same dot a shade fainter, so the
     live ones lead. -->
{#snippet square(kind: 'running' | 'awaiting' | 'rest' | 'ended')}
  <span class="sq {kind}" aria-hidden="true">
    {#if kind === 'running'}
      <span class="spin"></span>
    {:else if kind === 'awaiting'}
      <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M18 8a6 6 0 10-12 0c0 6-2.5 7.5-2.5 7.5h17S18 14 18 8z" /><path d="M13.7 19a2 2 0 01-3.4 0" /></svg>
    {:else}
      <span class="dot"></span>
    {/if}
  </span>
{/snippet}

<!-- A row's guides (the desktop's treeguide::draw): a 1px line down each level
     that runs on past the row, and a rounded elbow joining a child to its
     parent's line. -->
{#snippet guides(r: TreeRow<Item>)}
  {#each r.rails as goesOn, j (j)}
    {#if goesOn}<span class="gl" style="left:{j * 26 + 15}px"></span>{/if}
    {#if j + 1 === r.depth}<span class="elbow" style="left:{j * 26 + 15}px"></span>{/if}
  {/each}
  {#if r.kids}<span class="gl kid" style="left:{r.depth * 26 + 15}px"></span>{/if}
{/snippet}

{#snippet liveRow(m: TaggedMeta, heading: string)}
  {@const mark = markFor(m.cli)}
  {@const st = stateful(m)}
  {@const where = whereOf(m)}
  <!-- The codebase, only when the folder above does not already say it (a
       session under a workspace somebody named, or in Pinned). -->
  {@const proj = projectOf(m, heading)}
  {@const working = isWorking(st)}
  {@const awaiting = isAwaiting(st)}
  {@const agents = app.liveAgents(m)}
  {@const isCurrent = app.activeId === m.id && app.activeMachineId === m.machineId}
  <!-- The attention model: a working row RECEDES (there is nothing for you in
       it until it stops) and the prominence goes to the one that finished while
       you were away. Woke is a session back from a snooze; it outranks Done
       because you explicitly asked to be re-shown it. -->
  {@const seenAt = visited.at(m.machineId, m.id)}
  {@const attention = { state: st.state, turn_ended_at: m.turn_ended_at }}
  {@const doneUnread = isUnreadDone(attention, seenAt)}
  {@const woke = isWoke({ ...m, state: st.state }, nowSlow)}
  {@const receding = recedes(attention, seenAt, isCurrent)}
  <div
    class="row"
    class:current={isCurrent}
    class:waiting={awaiting}
    class:receding
    class:unread={doneUnread || woke}
  >
    <button class="hit" onclick={() => app.open(m.machineId, m.id)}>
      {@render square(squareFor(true, app.liveState(m)))}
      <span class="tname">{shortName(m)}</span>
      {#if proj}<span class="where">{proj}</span>{/if}
      {#if where}<span class="where mono">{where}</span>{/if}
      {#if mark.label !== 'Claude'}{@render brand(mark)}{/if}
      <!-- Named states, in priority: blocked on you, then in motion, then back
           from a snooze, then finished-unseen. Only states worth trusting are
           named: a resumed session reports `starting` until its first prompt. -->
      {#if awaiting}
        <span class="status needs">Needs you</span>
      {:else if working}
        <span class="status working mono">
          {workedFor(app.liveTurnStart(m), now)}{#if agents > 0}<span class="agentsn"> · {agentsLabel(agents)}</span>{/if}
        </span>
      {:else if agents > 0}
        <!-- The turn is over and agents are still at it: they were sent to the
             background. Not Done, and not idle, because work is still happening. -->
        <span class="status working">{agentsLabel(agents)} in the background</span>
      {:else if woke}
        <span class="status wokep">Woke</span>
      {:else if doneUnread}
        <span class="status done">
          <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 6L9 17l-5-5" /></svg>
          Done
        </span>
      {/if}
    </button>
    <SessionMenu
      machineId={m.machineId}
      id={m.id}
      title={shortName(m)}
      pinned={m.pinned}
      workspace={m.workspace ?? ''}
      projects={m.projects ?? 0}
      snoozedUntil={m.snoozed_until ?? 0}
      kind="live"
    />
  </div>
{/snippet}

{#snippet pastRow(h: TaggedHistoryEntry)}
  <!-- A past session is its title alone, with its age on hover (always on a
       touch screen, which has no hover). It dims past a day so brightness
       carries recency a second way. -->
  {@const woke = isWoke(h, nowSlow)}
  {@const isCurrent = app.activeId === h.id && app.activeMachineId === h.machineId}
  <div class="row past" class:current={isCurrent} class:stale={isStale(h.mtime) && !woke} class:unread={woke}>
    <button class="hit" onclick={() => resume(h)} disabled={!!resuming}>
      {@render square('ended')}
      <span class="tname">{resuming === h.id ? 'Resuming…' : h.title}</span>
      {#if h.repo && wtName(h) && wtName(h) !== h.title}
        <span class="where mono" title="On {h.branch} in {h.cwd}">{wtName(h)}</span>
      {/if}
      {#if woke}
        <span class="status wokep">Woke</span>
      {:else}
        <span class="status tail mono" title={h.mtime}>{shortAgo(h.mtime)}</span>
      {/if}
    </button>
    <SessionMenu
      machineId={h.machineId}
      id={h.id}
      title={h.title}
      pinned={h.pinned}
      workspace={h.workspace ?? ''}
      snoozedUntil={h.snoozed_until ?? 0}
      kind="recent"
    />
  </div>
{/snippet}

{#snippet snoozedRow(machineId: string, id: string, title: string, until: number, kind: 'live' | 'recent', activate: () => void)}
  <!-- Opening a snoozed session IS waking it: app.open clears the snooze, so
       there is no separate wake affordance on the row beyond the menu's. -->
  <div class="row snz">
    <button class="hit" onclick={activate} disabled={!!resuming}>
      {@render square('ended')}
      <span class="tname">{resuming === id ? 'Resuming…' : title}</span>
      <span class="status snin mono">in {snoozeIn(until, nowSlow)}</span>
    </button>
    <SessionMenu {machineId} {id} {title} snoozedUntil={until} {kind} />
  </div>
{/snippet}

{#snippet machineRow(n: Extract<TreeRow<Item>['node'], { kind: 'machine' }>)}
  {@const note =
    n.reach !== 'online' && (n.empty || !n.open)
      ? { text: n.reach === 'offline' ? 'offline' : 'checking', cls: '' }
      : !n.open && n.needs > 0
        ? { text: `${n.needs} need${n.needs === 1 ? 's' : ''} you`, cls: 'needs' }
        : !n.open && n.working > 0
          ? { text: `${n.working} working`, cls: 'working' }
          : null}
  <button
    class="trow mrow"
    class:off={n.reach === 'offline'}
    onclick={() => setFold(n.key, !n.open)}
    aria-expanded={n.open}
    title={n.self ? `${n.label} (this machine)` : n.label}
  >
    {#if n.laptop}
      <svg class="ti" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="5" width="16" height="11" rx="1.5" /><path d="M2 19h20" /></svg>
    {:else}
      <svg class="ti" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="4" width="17" height="7" rx="1.5" /><rect x="3.5" y="13" width="17" height="7" rx="1.5" /><path d="M7 7.5h.01M7 16.5h.01" /></svg>
    {/if}
    <span class="mlabel">{n.label}</span>
    <!-- Three reach states, never two: a peer nobody has asked yet is not offline. -->
    <span class="reach {n.reach}" aria-label={n.reach}></span>
    {#if note}<span class="tnote {note.cls}">{note.text}</span>{/if}
  </button>
{/snippet}

{#snippet folderRow(f: Folder<Item>, open: boolean)}
  {@const target = groupStartTarget(f)}
  <div class="trow frow" class:open class:named={f.named}>
    <!-- The folder's icon is its toggle, open or closed, as in the desktop app:
         no caret. -->
    <button
      class="ftoggle"
      onclick={() => setFold(f.key, !open)}
      aria-expanded={open}
      title={f.named ? 'Workspace' : f.other ? 'Sessions with no codebase of their own' : (target?.cwd ?? 'Project directory')}
    >
      {#if open}
        <svg class="ti" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M3 18V6.5A1.5 1.5 0 014.5 5H9l2 2h7.5A1.5 1.5 0 0120 8.5V10" /><path d="M3 18l2.6-7.2A1.5 1.5 0 017 9.8h14l-2.7 7.4A1.5 1.5 0 0116.9 18z" /></svg>
      {:else}
        <svg class="ti" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M3 7a2 2 0 012-2h4l2 2h8a2 2 0 012 2v8a2 2 0 01-2 2H5a2 2 0 01-2-2z" /></svg>
      {/if}
      <span class="glabel">{f.label}</span>
      <!-- What the folder's live sessions are doing ("2 working · 1 needs you"),
           in place of the count when there is something to say. -->
      {#if folderState(f)}
        <span class="tnote fstate" class:needs={needsAttention(liveStatesOf(f))}>{folderState(f)}</span>
      {:else}
        <span class="tnote count mono">{f.items.length}</span>
      {/if}
    </button>
    <!-- What the folder offers: a new session in it, a new worktree session
         when it is a repository, and clearing its past sessions. They take the
         count's place on hover, and rest visible on a touch screen. -->
    <span class="facts">
      {#if target}
        {#if isRepo[target.cwd]}
          <Hint
            title="Another agent, no collisions"
            body="Say what the work is and which branch to cut from, and it happens in a separate checkout of that branch. Another agent can work there while this checkout stays exactly as you left it. It is git's own worktree feature, so the repository itself is untouched."
          >
            <button
              class="fa"
              disabled={starting[f.key]}
              onclick={() => openWorktree(f.key, target)}
              aria-label="New worktree session in {f.label}"
            >
              <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M6 3v12M6 21a2 2 0 100-4 2 2 0 000 4zM6 7a2 2 0 100-4 2 2 0 000 4zM18 11a2 2 0 100-4 2 2 0 000 4zM18 9v2a4 4 0 01-4 4H6" /></svg>
            </button>
          </Hint>
        {/if}
        <button
          class="fa"
          disabled={starting[f.key]}
          onclick={() => startInGroup(f.key, target.machineId, target.cwd)}
          title="New session in {target.cwd}"
          aria-label="New session in {f.label}"
        >
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><path d="M12 5v14M5 12h14" /></svg>
        </button>
      {/if}
      <!-- Clearing a whole folder: only its past sessions, armed like the
           session Close action (one tap says how many, a second inside three
           seconds deletes them), and never offered while one is live. -->
      {#if pastOf(f).length > 0 && liveCountOf(f) === 0}
        <button
          class="fa trash"
          class:armed={armedGroup === f.key}
          onclick={() => clearGroup(f)}
          title={armedGroup === f.key
            ? `Tap again to delete ${pastOf(f).length} past ${pastOf(f).length === 1 ? 'session' : 'sessions'} in ${f.label}`
            : `Delete the past sessions in ${f.label}`}
          aria-label="Delete the past sessions in {f.label}"
        >
          {#if armedGroup === f.key}
            <span class="garm mono">{pastOf(f).length}</span>
          {:else}
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7h16M9 7V5h6v2M6 7l1 13h10l1-13" /></svg>
          {/if}
        </button>
      {/if}
    </span>
  </div>
{/snippet}

{#snippet navItem(label: string, tint: string, active: boolean, onclick: () => void, icon: Snippet, count?: number)}
  <button class="nav" class:on={active} {onclick} aria-current={active ? 'page' : undefined} aria-label={label}>
    <span class="tsq {tint}" aria-hidden="true">{@render icon()}</span>
    <span class="nlbl">{label}</span>
    {#if count}<span class="badge">{count}</span>{/if}
  </button>
{/snippet}

{#snippet icPlus()}<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><path d="M12 5v14M5 12h14" /></svg>{/snippet}
{#snippet icSearch()}<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="11" cy="11" r="6.5" /><path d="M20 20l-4.2-4.2" /></svg>{/snippet}
{#snippet icBell()}<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M18 8a6 6 0 10-12 0c0 6-2.5 7.5-2.5 7.5h17S18 14 18 8z" /><path d="M13.7 19a2 2 0 01-3.4 0" /></svg>{/snippet}
{#snippet icEye()}<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12z" /><circle cx="12" cy="12" r="3" /></svg>{/snippet}
{#snippet icChart()}<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M4 20h16" /><path d="M7 20v-5" /><path d="M12 20V9" /><path d="M17 20v-8" /></svg>{/snippet}
{#snippet icGear()}{@render gear()}{/snippet}

{#if wtPanel}
  <WorktreeStart
    base={app.baseForMachine(wtPanel.machineId)}
    machineId={wtPanel.machineId}
    repo={wtPanel.cwd}
    busy={!!starting[wtPanel.key]}
    onclose={() => (wtPanel = null)}
    onstart={(prompt, spec) => {
      // Held open until the start resolves rather than closed on the click: a
      // worktree runs its setup command before the agent may touch the tree, and
      // that can take a while. A dialog that vanished into a quiet sidebar for a
      // minute would read as a click that did nothing.
      const p = wtPanel!
      startInGroup(p.key, p.machineId, p.cwd, spec, prompt).finally(() => {
        if (wtPanel === p) wtPanel = null
      })
    }}
  />
{/if}

<div class="sb">
  <header class:nightly>
    <span class="wm">kunai</span>
    <div class="actions">
      <!-- On a phone the sidebar is the whole screen, so the moon and sun live
           here; on a wider screen they sit in the main pane's top bar. -->
      <span class="phoneonly"><ThemeToggle size={40} /></span>
      <button
        class="icon deskonly"
        onclick={() => app.toggleSidebar()}
        aria-label="Collapse sidebar"
        title="Collapse sidebar"
      >
        {@render railIcon()}
      </button>
    </div>
  </header>

  {#if app.showSettings}
    <!-- Settings swaps the sidebar for its own tree (S7): App, this machine,
         then every other machine, folded. -->
    <div class="list"><SettingsTree /></div>
  {:else}
  <!-- The approved nav: each item's icon in a tinted square of its own. -->
  <nav class="navs" aria-label="Sessions">
    {@render navItem('New session', 'clay', app.showNew, () => app.newSession(), icPlus)}
    {@render navItem('Search', 'blue', searchShown, onSearch, icSearch)}
    <div class="needswrap">
      {@render navItem('Needs you', 'peach', needsOpen, onNeeds, icBell, needsYou.length)}
      {#if needsOpen}
        <button class="fscrim" onclick={() => (needsOpen = false)} aria-label="Close"></button>
        <div class="fpop needs" role="menu">
          {#if needsYou.length === 0}
            <p class="pnone">Nothing is waiting on you.</p>
          {/if}
          {#each needsYou as m (m.machineId + ':' + m.id)}
            <button
              class="fopt"
              role="menuitem"
              onclick={() => {
                needsOpen = false
                app.open(m.machineId, m.id)
              }}
            >
              {@render square('awaiting')}
              <span class="mlabel">{shortName(m)}</span>
              {#if multi}<span class="fcount mono">{machineLabel(m.machineId)}</span>{/if}
            </button>
          {/each}
        </div>
      {/if}
    </div>
    {@render navItem('Reviews', 'purple', false, onReviews, icEye)}
  </nav>

  {#if searchShown}
    <!-- Search and machine scope share one hairline bar: both narrow the list. -->
    <div class="filterbar">
      <div class="fbar">
        <svg class="mag" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="11" cy="11" r="7" /><path d="M21 21l-4.3-4.3" /></svg>
        <input type="search" placeholder="Search sessions" bind:value={q} bind:this={searchEl} onkeydown={onSearchKey} autocomplete="off" />
        {#if multi}
          <button class="scope" onclick={() => (filterOpen = !filterOpen)} aria-label="Filter by machine">
            <span class="fdot" class:live={currentFilter?.online}></span>
            <span class="mlabel mono">{currentFilter ? currentFilter.label : 'All'}</span>
            <svg class="chev" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M6 9l6 6 6-6" /></svg>
          </button>
        {/if}
      </div>
      {#if multi && filterOpen}
        <button class="fscrim" onclick={() => (filterOpen = false)} aria-label="Close"></button>
        <div class="fpop">
          <button class="fopt" class:on={app.machineFilter === 'all'} onclick={() => pickFilter('all')}>
            <span class="fdot"></span>
            <span class="mlabel mono">All machines</span>
            <span class="fcount">{app.sessions.length}</span>
          </button>
          {#each app.machines as m (m.id)}
            <button class="fopt" class:on={app.machineFilter === m.id} onclick={() => pickFilter(m.id)} title={m.url}>
              <span class="fdot" class:live={m.online}></span>
              <span class="mlabel mono">{m.label}</span>
              {#if activeCount(m.id)}<span class="fcount">{activeCount(m.id)}</span>{/if}
            </button>
          {/each}
        </div>
      {/if}
    </div>
  {/if}

  <div class="list">
    <div class="homewrap"><Home compact /></div>

    {#if app.listError}
      <p class="note mono">{app.listError}</p>
    {/if}

    {#if hasPinned}
      <!-- Pinned is a priority list across everything, so it stays one list
           above the tree. -->
      <div class="sec">Pinned</div>
      {#each pinnedActive as m (m.machineId + ':' + m.id)}
        <div class="trow-wrap">{@render liveRow(m, '')}</div>
      {/each}
      {#each pinnedRecent as h (h.machineId + ':' + h.id)}
        <div class="trow-wrap">{@render pastRow(h)}</div>
      {/each}
      <div class="secgap"></div>
    {/if}

    <div class="tree" role="tree" aria-label="Sessions by machine and folder">
      {#each rows as r, i (r.node.kind === 'session' ? `s:${r.node.item.kind}:${r.node.item.machineId}:${r.node.item.kind === 'live' ? r.node.item.m.id : r.node.item.h.id}` : `${r.node.kind}:${r.node.key}:${i}`)}
        <div
          class="tr"
          class:gap={i > 0 && r.depth === 0}
          class:delegated={r.node.kind === 'session' && !!rowKey(r.node.item).parent}
          role="treeitem"
          aria-level={r.depth + 1}
          aria-selected={false}
        >
          {@render guides(r)}
          <div class="tc" style="padding-left:{r.depth * 26}px">
            {#if r.node.kind === 'machine'}
              {@render machineRow(r.node)}
            {:else if r.node.kind === 'folder'}
              {@render folderRow(r.node.folder, r.node.open)}
            {:else if r.node.kind === 'session'}
              {#if r.node.item.kind === 'live'}
                {@render liveRow(r.node.item.m, folderLabelOf(r.node.item))}
              {:else}
                {@render pastRow(r.node.item.h)}
              {/if}
            {:else}
              {@const key = r.node.key}
              <button class="trow more" onclick={() => toggleShowAll(key)}>
                {r.node.all ? 'Show fewer' : `${r.node.hidden} more`}
              </button>
            {/if}
          </div>
        </div>
      {/each}
    </div>

    <!-- The snoozed shelf: sessions parked until a time, or until they need you,
         whichever comes first. Collapsed by default because its whole job is to
         be out of the way; the count answers "is anything parked". -->
    {#if snoozedCount > 0}
      <button class="snhead" onclick={() => (snoozeOpen = !snoozeOpen)} aria-expanded={snoozeOpen}>
        <svg class="snchev" class:openc={snoozeOpen} width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 9l6 6 6-6" /></svg>
        Snoozed
        <span class="sncount mono">{snoozedCount}</span>
      </button>
      {#if snoozeOpen}
        {#each snoozedActive as m (m.machineId + ':' + m.id)}
          <div class="trow-wrap">{@render snoozedRow(m.machineId, m.id, shortName(m), m.snoozed_until ?? 0, 'live', () => app.open(m.machineId, m.id))}</div>
        {/each}
        {#each snoozedRecent as h (h.machineId + ':' + h.id)}
          <div class="trow-wrap">{@render snoozedRow(h.machineId, h.id, h.title, h.snoozed_until ?? 0, 'recent', () => resume(h))}</div>
        {/each}
      {/if}
    {/if}

    {#if app.history.length > 0}
      <!-- Everything past the newest RECENT_MAX, searchable and paginated. -->
      <button class="viewall" onclick={() => app.openAllSessions()}>All sessions →</button>
    {/if}

    <!-- app.listed is what makes this honest rather than merely quiet: nothing
         is shown until a round has finished, so a machine full of work never
         opens on "No sessions yet". -->
    {#if app.listed && activeList.length === 0 && recentList.length === 0 && !app.listError}
      <div class="empty">
        <p class="e1">{query ? 'No matches' : 'No sessions yet'}</p>
        <p class="e2">
          {query ? 'Try a different search.' : 'Start one in any project directory on your machine.'}
        </p>
      </div>
    {/if}
  </div>

  <div class="foot">
    <!-- An available update sits here, above the destinations, because the
         sidebar is the only chrome that is always on screen. ONE row, however
         many machines are behind: they all track the same channel. -->
    {#if outdatedMachines.length}
      <UpdateNudge machines={outdatedMachines} />
    {/if}
    {#if !outdatedMachines.length && app.versionCheckFailed}
      <!-- A check that could not run has to say so: showing nothing is exactly
           what "you are up to date" looks like. -->
      <p class="ufail mono" title={app.versionCheckFailed}>{app.versionCheckFailed}</p>
    {/if}
    {#if notif !== 'unsupported' && notif !== 'granted'}
      {#if notifHint}<p class="hint">{notifHint}</p>{/if}
      <button class="notif" onclick={toggleNotif}>
        <span class="ndot"></span>
        Enable notifications
      </button>
    {/if}
    <div class="rule"></div>
    <!-- Places you go now and then, out of the way of the session list. Accounts,
         Providers and Channels are rows of Settings (and the account below opens
         Accounts). -->
    <div class="footnav">
    {@render navItem('Usage', 'green', app.showUsage, () => app.openUsage(), icChart)}
    {@render navItem('Settings', 'grey', app.showSettings && app.settingsSection !== 'accounts', () => app.openSettings(), icGear)}
    <!-- Which account new work runs on and how much of its 5-hour window is
         gone; it opens the accounts. -->
    <button
      class="nav account"
      class:on={app.showSettings && app.settingsSection === 'accounts'}
      aria-current={app.showSettings && app.settingsSection === 'accounts' ? 'page' : undefined}
      onclick={() => app.openAccounts()}
      title="Accounts"
      aria-label="Accounts"
    >
      <span class="tsq peach" aria-hidden="true">{@render brand(markFor(account))}</span>
      <span class="nlbl acct">
        {accountName}
        {#if multi && selfMachine}<span class="amach">{selfMachine.label}</span>{/if}
      </span>
      {#if accountUsed !== null}
        <span class="aq mono">{Math.round(accountUsed)}% of 5h</span>
      {:else}
        <svg class="aq" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M8 9l4-4 4 4M8 15l4 4 4-4" /></svg>
      {/if}
    </button>
    </div>
  </div>
  {/if}
</div>

<style>
  /* The sidebar, in the desktop app's shape: a serif wordmark, the tinted-square
     nav, the machine > folder > session tree with curved guides, and Usage,
     Settings and the account under a hairline at the foot. */
  .sb {
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--bg-raised);
    /* Rows are a touch taller on a touch screen, where 40px is the floor for
       something a finger has to hit. */
    --rowh: 30px;
    --navh: 36px;
  }
  @media (pointer: coarse), (max-width: 860px) {
    .sb {
      --rowh: 44px;
      --navh: 44px;
    }
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: calc(var(--safe-top) + 12px) 12px 4px 18px;
    min-height: calc(var(--safe-top) + 52px);
  }
  .wm {
    font-family: var(--serif);
    font-weight: 500;
    font-size: 23px;
    letter-spacing: -0.01em;
    color: var(--text);
    line-height: 1;
  }
  /* Nightly channel only: a night-sky header so a nightly build is obvious at a
     glance (a pale lavender wash on the cream page). The single deliberate
     exception to the no-gradients rule. */
  header.nightly {
    background-image: linear-gradient(180deg, #ebe6f7 0%, transparent 100%);
  }
  :global(:root[data-theme='dark']) header.nightly {
    background-image:
      radial-gradient(1.2px 1.2px at 18% 34%, rgba(255, 255, 255, 0.85), transparent 60%),
      radial-gradient(1px 1px at 40% 20%, rgba(255, 255, 255, 0.6), transparent 60%),
      radial-gradient(1.3px 1.3px at 63% 44%, rgba(255, 255, 255, 0.8), transparent 60%),
      radial-gradient(1px 1px at 82% 26%, rgba(255, 255, 255, 0.55), transparent 60%),
      radial-gradient(1px 1px at 52% 66%, rgba(255, 255, 255, 0.5), transparent 60%),
      radial-gradient(1px 1px at 30% 72%, rgba(255, 255, 255, 0.5), transparent 60%),
      radial-gradient(1.4px 1.4px at 90% 58%, rgba(255, 255, 255, 0.7), transparent 60%),
      radial-gradient(1px 1px at 9% 60%, rgba(255, 255, 255, 0.45), transparent 60%),
      radial-gradient(130% 100% at 25% -35%, #3a2f6e 0%, #241d49 45%, transparent 80%),
      linear-gradient(180deg, #1d1739 0%, transparent 100%);
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .icon {
    width: 32px;
    height: 32px;
    border-radius: 8px;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-2);
  }
  .icon:hover {
    background: var(--hov);
    color: var(--text);
  }
  .deskonly,
  .phoneonly {
    display: none;
  }
  @media (min-width: 861px) {
    .deskonly {
      display: flex;
    }
  }
  @media (max-width: 860px) {
    .phoneonly {
      display: flex;
    }
  }

  /* --- the nav: tinted squares ------------------------------------------- */
  .navs {
    display: flex;
    flex-direction: column;
    gap: 1px;
    padding: 6px 10px 6px;
  }
  .nav {
    width: 100%;
    height: var(--navh);
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 8px;
    border-radius: 10px;
    font-size: 14px;
    color: var(--text);
    text-align: left;
  }
  .nav:hover {
    background: var(--hov);
  }
  .nav.on {
    background: var(--nav-on);
    font-weight: 550;
  }
  .nlbl {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tsq {
    flex: none;
    width: 26px;
    height: 26px;
    border-radius: 8px;
    display: grid;
    place-items: center;
  }
  .tsq.clay {
    background: var(--accent);
    color: var(--on-accent);
  }
  .tsq.blue {
    background: var(--tint-blue-bg);
    color: var(--tint-blue);
  }
  .tsq.peach {
    background: var(--tint-peach-bg);
    color: var(--tint-peach);
  }
  .tsq.purple {
    background: var(--tint-purple-bg);
    color: var(--tint-purple);
  }
  .tsq.green {
    background: var(--tint-green-bg);
    color: var(--tint-green);
  }
  .tsq.grey {
    background: var(--tint-grey-bg);
    color: var(--tint-grey);
  }
  /* The red count on Needs you: the one loud thing in the nav. */
  .badge {
    flex: none;
    min-width: 18px;
    height: 18px;
    padding: 0 6px;
    border-radius: 9px;
    background: var(--badge);
    color: var(--on-accent);
    font-size: 11.5px;
    font-weight: 600;
    display: grid;
    place-items: center;
  }
  .needswrap {
    position: relative;
  }
  .fpop.needs {
    left: 0;
    right: 0;
  }
  .pnone {
    margin: 0;
    padding: 9px 10px;
    font-size: 13px;
    color: var(--text-3);
  }

  /* --- search ------------------------------------------------------------- */
  .filterbar {
    position: relative;
    padding: 2px 10px 6px;
  }
  .fbar {
    display: flex;
    align-items: center;
    gap: 9px;
    height: 36px;
    padding: 0 5px 0 11px;
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 10px;
    color: var(--text-4);
  }
  .fbar:focus-within {
    border-color: var(--border-2);
  }
  .mag {
    flex: none;
    color: var(--text-4);
  }
  .fbar input {
    flex: 1;
    min-width: 0;
    background: none;
    border: none;
    outline: none;
    padding: 0;
    font-size: 14px;
    color: var(--text);
  }
  .fbar input::placeholder {
    color: var(--placeholder);
  }
  .fbar input::-webkit-search-cancel-button {
    -webkit-appearance: none;
  }
  .scope {
    flex: none;
    display: flex;
    align-items: center;
    gap: 6px;
    height: 24px;
    padding: 0 7px 0 10px;
    border-left: 1px solid var(--border);
    color: var(--text-3);
    font-size: 12px;
  }
  .scope:hover {
    color: var(--text);
  }
  .mlabel {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .scope .mlabel {
    max-width: 82px;
  }
  .chev {
    flex: none;
    color: var(--text-4);
  }
  .fdot {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--text-4);
  }
  .fdot.live {
    background: var(--live);
  }
  .fscrim {
    position: fixed;
    inset: 0;
    z-index: 30;
  }
  .fpop {
    position: absolute;
    z-index: 31;
    top: calc(100% + 2px);
    left: 10px;
    right: 10px;
    padding: 5px;
    background: var(--pop-bg);
    border: 1px solid var(--border);
    border-radius: 12px;
    box-shadow: var(--shadow-pop);
    max-height: 60vh;
    overflow-y: auto;
  }
  .fopt {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 9px;
    min-height: 36px;
    padding: 6px 9px;
    border-radius: 8px;
    color: var(--text-2);
    font-size: 13px;
    text-align: left;
  }
  .fopt:hover,
  .fopt.on {
    background: var(--hov);
    color: var(--text);
  }
  .fopt .mlabel {
    flex: 1;
  }
  .fcount {
    flex: none;
    color: var(--text-3);
    font-size: 11px;
  }

  /* --- the list ----------------------------------------------------------- */
  .list {
    flex: 1;
    /* Without min-height:0 a flex scroll-child can refuse to shrink and overflow
       under the footer (seen on iOS). */
    min-height: 0;
    overflow-y: auto;
    padding: 4px 10px 14px;
  }
  /* The dashboard lives in the main pane on desktop; on phones the sidebar IS
     the home screen, so it renders here. */
  .homewrap {
    display: none;
  }
  @media (max-width: 860px) {
    .homewrap {
      display: block;
      padding: 4px 4px 18px;
    }
  }
  .note {
    margin: 6px 8px;
    font-size: 12px;
    color: var(--text-3);
  }
  .sec {
    padding: 10px 8px 4px;
    font-size: 12px;
    font-weight: 500;
    color: var(--text-3);
  }
  .secgap {
    height: 10px;
  }
  .tree {
    padding-top: 4px;
  }

  /* A tree row: its guides, then its content at its indent. */
  .tr {
    position: relative;
    min-height: var(--rowh);
  }
  .tr.gap {
    margin-top: 3px;
  }
  .tc {
    position: relative;
    min-width: 0;
  }
  .tr.delegated .tc {
    margin-left: 14px;
  }
  .gl {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 1px;
    background: var(--guide);
    pointer-events: none;
  }
  .gl.kid {
    top: calc(var(--rowh) / 2 + 7px);
    height: calc(var(--rowh) / 2 - 7px);
    bottom: auto;
  }
  /* The elbow: down from the top, a rounded corner, across. */
  .elbow {
    position: absolute;
    top: 0;
    width: 9px;
    height: calc(var(--rowh) / 2 + 1px);
    border-left: 1px solid var(--guide);
    border-bottom: 1px solid var(--guide);
    border-bottom-left-radius: 6px;
    pointer-events: none;
  }

  .trow {
    position: relative;
    width: 100%;
    height: var(--rowh);
    display: flex;
    align-items: center;
    padding: 0 8px;
    border-radius: 7px;
    font-size: 13px;
    color: var(--text-2);
    text-align: left;
  }
  .ti {
    flex: none;
  }
  /* A machine: its icon, its name, a reachability dot, and what it says when
     folded or unreachable. */
  .mrow:hover,
  .frow:hover {
    background: var(--hov);
  }
  .mrow .ti {
    color: var(--text-2);
  }
  .mrow .mlabel {
    margin-left: 10px;
    font-weight: 600;
    color: var(--text-2);
  }
  .mrow.off .mlabel {
    font-weight: 500;
    color: var(--text-3);
  }
  .reach {
    flex: none;
    width: 6px;
    height: 6px;
    margin-left: 7px;
    border-radius: 50%;
  }
  .reach.online {
    background: var(--live);
  }
  .reach.checking {
    background: var(--dot-rest);
  }
  .reach.offline {
    border: 1px solid var(--text-4);
  }
  .tnote {
    flex: none;
    margin-left: auto;
    padding-left: 8px;
    font-size: 11.5px;
    color: var(--text-3);
  }
  .tnote.needs {
    color: var(--busy);
  }
  .tnote.working {
    color: var(--run);
  }
  .tnote.fstate {
    color: var(--run);
  }
  .tnote.fstate.needs {
    color: var(--busy);
  }

  /* A folder: its open or closed icon is the toggle; its count sits on the
     right, and the actions take the count's place on hover. */
  .frow {
    padding: 0;
  }
  .ftoggle {
    flex: 1;
    min-width: 0;
    height: 100%;
    display: flex;
    align-items: center;
    padding: 0 8px;
    text-align: left;
  }
  .frow .ti {
    color: var(--text-3);
  }
  .glabel {
    flex: 1;
    min-width: 0;
    margin-left: 10px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 500;
    color: var(--text-2);
  }
  .frow.open .glabel {
    color: var(--text);
  }
  .frow.named .glabel {
    font-style: italic;
  }
  .facts {
    display: none;
    align-items: center;
    gap: 2px;
    padding-right: 4px;
  }
  @media (hover: hover) and (pointer: fine) {
    .frow:hover .facts,
    .frow:focus-within .facts {
      display: flex;
    }
    .frow:hover .count,
    .frow:focus-within .count,
    .frow:has(.armed) .count {
      display: none;
    }
    /* An armed trash stays on screen until it fires or disarms. */
    .frow:has(.armed) .facts {
      display: flex;
    }
  }
  @media (hover: none), (pointer: coarse) {
    .facts {
      display: flex;
    }
    .count {
      display: none;
    }
  }
  .fa {
    flex: none;
    width: 22px;
    height: 22px;
    border-radius: 6px;
    display: grid;
    place-items: center;
    color: var(--text-2);
  }
  .fa:hover,
  .fa:focus-visible {
    background: var(--sel);
    color: var(--text);
  }
  .fa.trash {
    color: var(--text-4);
  }
  .fa.trash:hover {
    color: var(--alert);
  }
  .fa.trash.armed {
    color: var(--on-accent);
    background: var(--alert);
    width: auto;
    min-width: 22px;
    padding: 0 6px;
  }
  .garm {
    font-size: 11px;
    font-weight: 650;
  }
  @media (pointer: coarse) {
    .fa {
      width: 34px;
      height: 34px;
    }
  }

  /* "N more" under a folder's newest few, or "Show fewer". */
  .more {
    font-size: 12.5px;
    color: var(--text-3);
  }
  .more:hover {
    background: var(--hov);
    color: var(--text-2);
  }

  /* A session. Live: its tinted square and "Needs you" or a timer. Past: the
     title alone, its age on hover. */
  .row {
    position: relative;
    display: flex;
    align-items: center;
    height: var(--rowh);
    border-radius: 7px;
    border: 1px solid transparent;
  }
  .row:hover {
    background: var(--hov);
  }
  /* A session stopped on you holds a faint amber ground, so it is found
     without reading. */
  .row.waiting:not(.current) {
    background: var(--ask-bg);
  }
  .row.current {
    background: var(--sel);
    border-color: var(--sel-line);
    box-shadow: var(--row-shadow);
  }
  .hit {
    flex: 1;
    min-width: 0;
    height: 100%;
    display: flex;
    align-items: center;
    gap: 0;
    padding: 0 4px 0 6px;
    font-size: 13px;
    color: var(--text);
    text-align: left;
  }
  .hit:disabled {
    cursor: default;
  }
  .sq {
    flex: none;
    width: 22px;
    height: 22px;
    margin-right: 10px;
    border-radius: 7px;
    display: grid;
    place-items: center;
    background: var(--tint-grey-bg);
  }
  .sq.running {
    background: var(--tint-blue-bg);
    color: var(--tint-blue);
  }
  .sq.awaiting {
    background: var(--tint-peach-bg);
    color: var(--tint-peach);
  }
  .sq .dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--dot-rest);
  }
  .sq.ended .dot {
    background: var(--dot-ended);
  }
  /* A past row in the tree is quieter still: no square, just the title. */
  .tree .row.past .sq {
    display: none;
  }
  .tree .row.past .hit {
    padding-left: 8px;
  }
  .spin {
    width: 11px;
    height: 11px;
    border-radius: 50%;
    border: 1.6px solid var(--spin-track);
    border-top-color: currentColor;
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .spin {
      animation: none;
    }
  }
  .tname {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row.past .tname,
  .row.snz .tname {
    color: var(--text-2);
  }
  .row.past:hover .tname,
  .row.snz:hover .tname {
    color: var(--text);
  }
  .row.stale .tname {
    color: var(--text-3);
  }
  .row.unread .tname {
    font-weight: 600;
    color: var(--text);
  }
  .row.receding .tname {
    color: var(--text-2);
  }
  .row.current .tname {
    color: var(--text);
    font-weight: 500;
  }
  .where {
    flex: 0 1 auto;
    min-width: 0;
    margin-left: 7px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 11px;
    color: var(--text-3);
  }
  .mark {
    flex: none;
    margin-left: 6px;
  }
  .tsq .mark {
    margin: 0;
    width: 14px;
    height: 14px;
  }
  .status {
    flex: none;
    margin-left: auto;
    padding-left: 8px;
    font-size: 12px;
    color: var(--text-3);
    display: inline-flex;
    align-items: center;
    gap: 4px;
    white-space: nowrap;
  }
  .status.working {
    color: var(--run);
  }
  .agentsn {
    font-family: var(--sans);
  }
  .status.needs,
  .status.wokep {
    color: var(--busy);
    font-weight: 550;
  }
  .status.done {
    color: var(--live);
  }
  .tail {
    font-size: 11px;
  }
  @media (hover: hover) and (pointer: fine) {
    .tree .row.past .tail {
      visibility: hidden;
    }
    .tree .row.past:hover .tail {
      visibility: visible;
    }
  }
  /* The per-row menu (SessionMenu). With a pointer it waits for hover and
     takes the status's place (a row's right side yields its slot to the menu,
     as it always has); on a touch screen it rests visible, in the row's own
     flow, at a size a finger can hit. */
  .row:hover :global(.trigger),
  .row:focus-within :global(.trigger) {
    opacity: 1;
  }
  .row :global(.trigger) {
    width: 24px;
    height: 24px;
    background: none;
  }
  .row :global(.wrap.wrap) {
    right: 4px;
    margin-top: -12px;
  }
  @media (hover: hover) and (pointer: fine) {
    .row:hover .status,
    .row:has(:global(.wrap.open)) .status {
      visibility: hidden;
    }
    .row:hover .hit {
      padding-right: 30px;
    }
  }
  @media (hover: none), (pointer: coarse) {
    .row :global(.wrap.wrap) {
      position: relative;
      right: auto;
      top: auto;
      margin: 0 2px 0 0;
      flex: none;
    }
    .row :global(.trigger) {
      width: 36px;
      height: 36px;
    }
  }
  /* A row whose menu is open stays highlighted and lifts into its own layer so
     its dropdown paints above the rows below it. */
  .row:has(:global(.wrap.open)) {
    background: var(--hov);
    z-index: 20;
  }
  .tr:has(:global(.wrap.open)) {
    z-index: 20;
  }

  /* The snoozed shelf's heading. */
  .snhead {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 32px;
    padding: 0 8px;
    margin-top: 14px;
    font-size: 12.5px;
    color: var(--text-3);
    text-align: left;
  }
  .snhead:hover {
    color: var(--text-2);
  }
  .snchev {
    transform: rotate(-90deg);
    transition: transform var(--t) var(--ease);
  }
  .snchev.openc {
    transform: rotate(0deg);
  }
  .sncount {
    font-size: 11.5px;
    color: var(--text-4);
  }
  .snin {
    color: var(--text-4);
  }

  .viewall {
    width: 100%;
    display: block;
    min-height: 32px;
    padding: 6px 8px;
    margin-top: 8px;
    border-radius: 7px;
    color: var(--text-3);
    font-size: 12.5px;
    text-align: left;
  }
  .viewall:hover {
    background: var(--hov);
    color: var(--text);
  }
  .empty {
    text-align: center;
    margin-top: 18vh;
    padding: 0 30px;
  }
  .e1 {
    font-size: 15px;
    font-weight: 550;
    color: var(--text);
    margin: 0 0 5px;
  }
  .e2 {
    font-size: 13.5px;
    color: var(--text-3);
    margin: 0;
    line-height: 1.55;
  }

  /* --- the foot ----------------------------------------------------------- */
  .foot {
    flex: none;
    position: relative;
    z-index: 2;
    display: flex;
    flex-direction: column;
    gap: 1px;
    padding: 0 10px calc(var(--safe-bottom) + 10px);
  }
  .rule {
    height: 1px;
    margin: 10px 8px 8px;
    background: var(--rule);
  }
  .hint {
    margin: 8px 8px 0;
    font-size: 12px;
    color: var(--text-3);
    line-height: 1.5;
  }
  /* Quiet: a version check that could not run is an answer that has not
     arrived, not an error. */
  .ufail {
    margin: 8px 8px 0;
    font-size: 10.5px;
    color: var(--text-4);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .foot > :global(.nudge) {
    margin-top: 8px;
  }
  .notif {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 32px;
    margin-top: 6px;
    padding: 0 8px;
    color: var(--text-3);
    font-size: 12px;
    border-radius: 7px;
  }
  .notif:hover {
    color: var(--text);
    background: var(--hov);
  }
  .ndot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--busy);
  }
  .footnav {
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  /* On a phone the sidebar is the whole screen and scrolls as one page: the
     nav, the dashboard and the tree together, so the tree is never squeezed
     into a slot between them. The places at the foot stay in reach of a thumb
     as one row along the bottom edge. */
  @media (max-width: 860px) {
    .sb {
      overflow-y: auto;
      overscroll-behavior-y: contain;
    }
    .list {
      flex: none;
      min-height: auto;
      overflow: visible;
      padding-bottom: 24px;
    }
    .foot {
      position: sticky;
      bottom: 0;
      margin-top: auto;
      background: var(--bg-raised);
      border-top: 1px solid var(--rule);
      padding: 4px 8px calc(var(--safe-bottom) + 6px);
    }
    .rule {
      display: none;
    }
    .footnav {
      flex-direction: row;
      gap: 4px;
    }
    .footnav .nav {
      flex: 1;
      min-width: 0;
      justify-content: center;
      gap: 8px;
      padding: 0 6px;
    }
    .footnav .nlbl {
      flex: 0 1 auto;
    }
    .footnav .aq,
    .footnav .amach {
      display: none;
    }
  }
  .acct {
    display: flex;
    align-items: baseline;
    gap: 5px;
  }
  .amach {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: 12.5px;
    color: var(--text-3);
  }
  .aq {
    flex: none;
    font-size: 11px;
    color: var(--text-3);
  }
</style>
