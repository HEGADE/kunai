<script lang="ts">
  import { app, type StartSpec } from '../lib/app.svelte'
  import { enablePush, pushState } from '../lib/push'
  import type { TaggedHistoryEntry, TaggedMeta } from '../lib/types'
  import { groupLabel, groupStartTarget } from '../lib/grouping'
  import {
    tree as buildTree,
    anyRollup,
    looksLikeLaptop,
    markOf,
    openKeys,
    RECENT_MAX,
    OTHER,
    isOther,
    type Folder,
    type MachineIn,
    type Mark,
    type Overrides,
    type Reach,
    type Rollup,
    type Row as TreeRow,
    type TreeItem,
  } from '../lib/sidebarTree'
  import { agentsLabel, clock } from '../lib/agents'
  import { shortAgo } from '../lib/reltime'
  import { isAwaiting, isUnreadDone, isWorking, recedes, summarise } from '../lib/sidebar'
  import { isSnoozed, isWoke, snoozeIn } from '../lib/snooze'
  import { visited } from '../lib/visited.svelte'
  import { markFor } from '../lib/providerMarks'
  import { isGitRepo } from '../lib/worktrees'
  import { updateAvailable } from '../lib/update'
  import { fetchQuery, keys, peek, SLOW_TTL, USAGE_TTL } from '../lib/query.svelte'
  import { usage } from '../lib/api'
  import { tick, type Snippet } from 'svelte'
  import ThemeToggle from './ThemeToggle.svelte'
  import Home from './Home.svelte'
  import SessionMenu from './SessionMenu.svelte'
  import UpdateNudge from './UpdateNudge.svelte'
  import WorktreeStart from './WorktreeStart.svelte'
  import SettingsTree from './SettingsTree.svelte'
  import Glyph from './Glyph.svelte'

  // The sidebar is the desktop app's (desktop/src/ui/shell/sidebar.rs,
  // sessions.rs, sidebarfoot.rs): the wordmark, the tinted-tile nav, a rule,
  // the pins, every machine with its folders and sessions joined by guides,
  // View all sessions, and Usage, Settings and the account under a rule. What
  // is a folder, what shows and what is open is lib/sidebarTree.ts's to decide.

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
          (m.branch ?? '').toLowerCase().includes(query) ||
          (m.workspace ?? '').toLowerCase().includes(query) ||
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
          (h.branch ?? '').toLowerCase().includes(query) ||
          (h.workspace ?? '').toLowerCase().includes(query) ||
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

  // Pinned sessions sit above the tree as plain rows, drawn from both the live
  // list and Recent (an id is in exactly one). They keep their own kind, so a
  // pinned live session still opens and a pinned past one still resumes.
  const pinnedActive = $derived(activeAwake.filter((m) => m.pinned))
  const pinnedRecent = $derived(recentAwake.filter((h) => h.pinned))
  const activeUnpinned = $derived(activeAwake.filter((m) => !m.pinned))
  const recentUnpinned = $derived(recentAwake.filter((h) => !h.pinned))
  // Starting a session from a folder. Keyed by the folder so one folder's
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

  // Which folder's worktree dialog is open. A worktree exists to hold a piece
  // of work, so it asks what that work is, which branch to cut from and how to
  // run it; all of that was being decided for you before.
  let wtPanel = $state<{ key: string; machineId: string; cwd: string } | null>(null)

  function openWorktree(key: string, target: { machineId: string; cwd: string }) {
    wtPanel = { key, machineId: target.machineId, cwd: target.cwd }
  }

  // One entry point for both folder actions. A prompt means the dialog was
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
  // directly is how a folder came to announce "1 working" on a session that had
  // already stopped to ask a question: the list is refreshed on a slow beat by
  // design, because a live session is supposed to report itself.
  const stateful = (m: TaggedMeta) => ({ state: app.liveState(m) })

  // The clock behind every "8:46". One timer for the whole list, not one per
  // row, and it only runs while something is actually working: a sidebar full
  // of finished sessions should not be waking the tab once a second.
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
  // "View all sessions": every machine and folder open, nothing held back.
  // Folding one while it is on ends it and keeps the rest open (not
  // remembered), as the desktop does.
  let viewAll = $state(false)
  let keptOpen = $state<Set<string>>(new Set())
  function setFold(key: string, open: boolean) {
    if (viewAll && !open) {
      viewAll = false
      keptOpen = openKeys(rows)
    }
    if (keptOpen.has(key)) {
      const next = new Set(keptOpen)
      next.delete(key)
      keptOpen = next
    }
    folds = { ...folds, [key]: open }
    try {
      localStorage.setItem(FOLDS_KEY, JSON.stringify(folds))
    } catch {
      // A browser refusing storage costs the memory of the choice, not the choice.
    }
  }
  function toggleViewAll() {
    viewAll = !viewAll
    keptOpen = new Set()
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
  // them back. Armed state is the folder's key rather than a boolean, so arming
  // one folder disarms any other: two armed deletes is two ways to delete the
  // wrong one.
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
    folderMenu = null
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

  // One list, grouped by folder, live and past together: a folder is where its
  // work lives whatever state that work is in, and the mark on each row says
  // which ones are running.
  type Row =
    | { kind: 'live'; m: TaggedMeta }
    | { kind: 'recent'; h: TaggedHistoryEntry }
  // The grouping fields are lifted onto the row because the tree groups by
  // what an item says about itself, and it must not have to know which of the
  // two shapes it is holding.
  type GroupedRow = Row & {
    machineId: string
    cwd: string
    workspace?: string
    projects?: number
    repo?: string
    project?: string
  }
  // The tree (lib/sidebarTree.ts, the desktop app's rules): machine > folder >
  // session. Each folder shows its newest few with the rest one click away
  // inside it, and everything older than RECENT_MAX is in All sessions. A
  // session whose folder is gone was a probe (a test's temp dir) and is not
  // shown; a pin is somebody's choice and stays.
  type Item = GroupedRow & TreeItem
  const items = $derived<Item[]>([
    ...activeUnpinned.map((m) => {
      const st = stateful(m)
      const agents = app.liveAgents(m)
      const running = isWorking(st) || agents > 0
      return {
        kind: 'live' as const,
        m,
        id: m.id,
        parent: m.parent,
        branch: m.branch,
        machineId: m.machineId,
        cwd: m.cwd,
        workspace: m.workspace,
        projects: m.projects,
        repo: m.repo,
        project: m.project,
        live: true,
        working: running || isAwaiting(st),
        awaiting: isAwaiting(st),
        running,
        unread: isUnreadDone({ state: st.state, turn_ended_at: m.turn_ended_at }, visited.at(m.machineId, m.id)),
        touched: nowSlow,
      }
    }),
    ...recentUnpinned
      .filter((h) => !h.cwd_gone)
      .slice(0, RECENT_MAX)
      .map((h) => ({
        kind: 'recent' as const,
        h,
        id: h.id,
        parent: h.parent,
        branch: h.branch,
        machineId: h.machineId,
        cwd: h.cwd,
        workspace: h.workspace,
        repo: h.repo,
        project: h.project,
        live: false,
        working: false,
        awaiting: false,
        running: false,
        unread: false,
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
      laptop: looksLikeLaptop(m.label) || (!!m.self && m.stats?.os === 'darwin'),
      items: items.filter((it) => it.machineId === m.id),
    })),
  )
  const rows = $derived<TreeRow<Item>[]>(
    buildTree(treeMachines, folds, nowSlow, {
      showAll,
      expandAll: viewAll || !!query,
      keptOpen,
    }),
  )
  // Ask about each folder as it appears, so the worktree action is only ever
  // offered where it can work. Once per folder, guarded by `probed`, so
  // re-rendering the list costs nothing.
  $effect(() => {
    for (const r of rows) {
      if (r.node.kind !== 'folder') continue
      const target = groupStartTarget(r.node.folder)
      if (target) probeRepo(target.machineId, target.cwd)
    }
  })

  // What the folder's live sessions are doing ("2 working · 1 needs you"),
  // said by its totals when it is closed and kept in its label for a screen
  // reader and a tooltip either way.
  const liveStatesOf = (f: Folder<Item>) =>
    f.items.filter((it) => it.kind === 'live').map((it) => stateful((it as Item & { kind: 'live' }).m))
  const folderState = (f: Folder<Item>) => summarise(liveStatesOf(f))
  const folderLabelOf = (it: Item) => (isOther(it) ? OTHER : groupLabel(it))

  // What this machine is called where it is the one you are on.
  const selfMachine = $derived(app.machines.find((m) => m.self) ?? app.machines[0])
  const thisWord = $derived(selfMachine?.stats?.os === 'darwin' ? 'This Mac' : 'This machine')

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
  const folderName = (m: TaggedMeta) => {
    const base = (m.repo || m.project || m.cwd).replace(/\/+$/, '')
    return base.split('/').slice(-1)[0] || base
  }

  // Search: the nav item (or Ctrl/Cmd+K) opens the field and the machine scope
  // beside it; the field stays while it holds a query or a scope.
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
  const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent)
  const searchKey = isMac ? '⌘K' : 'Ctrl+K'
  function onWindowKey(e: KeyboardEvent) {
    if ((e.metaKey || e.ctrlKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'k') {
      e.preventDefault()
      searchOpen = true
      tick().then(() => searchEl?.focus())
    }
  }

  // New session: the New session screen, aimed where new work starts, ready to
  // type into (the desktop's behaviour). Browsing for any folder is one click
  // from there.
  function onNew() {
    app.launchAt()
    if (typeof matchMedia === 'function' && matchMedia('(max-width: 860px)').matches) {
      document.querySelector('.sb')?.scrollTo({ top: 0, behavior: 'smooth' })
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

  // The codebase this session belongs to, ONLY when the folder above does not
  // already say it: a session sitting under a workspace somebody named.
  function projectOf(m: TaggedMeta, heading: string): string {
    const base = m.repo || m.project || m.cwd
    const name = base.replace(/\/+$/, '').split('/').slice(-1)[0] || ''
    return name && name !== heading ? name : ''
  }

  // Where the work lands, when that is somewhere the folder and the branch
  // line have not already said: a worktree's branch, or the path below the
  // project root. Nothing at all at the project root.
  const sameDir = (a: string, b: string) => a.replace(/\/+$/, '') === b.replace(/\/+$/, '')
  function whereOf(m: TaggedMeta): string {
    // A worktree's repo is the checkout it was made from, so a repo that IS
    // the folder is no worktree at all.
    if (m.repo && !sameDir(m.repo, m.cwd) && wtName(m)) return wtName(m)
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

  // A folder's menu, beside the row that opened it (the desktop puts it beside
  // the sidebar, level with the row).
  let folderMenu = $state<{ f: Folder<Item>; x: number; y: number } | null>(null)
  function openFolderMenu(e: MouseEvent, f: Folder<Item>) {
    e.stopPropagation()
    if (folderMenu?.f.key === f.key) {
      folderMenu = null
      return
    }
    const row = (e.currentTarget as HTMLElement).closest('.frow') as HTMLElement | null
    const r = (row ?? (e.currentTarget as HTMLElement)).getBoundingClientRect()
    const side = document.querySelector('.sb')?.getBoundingClientRect()
    const w = 232
    const x = side && side.right + 6 + w < innerWidth ? side.right + 6 : Math.max(8, innerWidth - w - 8)
    const y = side && side.right + 6 + w < innerWidth ? Math.max(12, r.top - 5) : r.bottom + 4
    folderMenu = { f, x, y: Math.min(y, innerHeight - 220) }
  }
</script>

<svelte:window onkeydown={onWindowKey} />

<!-- A leading mark: a peach bell while it waits, a blue ring while it works,
     a blue dot for a result nobody has opened, nothing for history. -->
{#snippet mark(kind: Mark, side = 21)}
  {#if kind === 'awaiting'}
    <span class="mk tile peach" style="--s:{side}px" aria-hidden="true"><Glyph name="bell-s" size={14} /></span>
  {:else if kind === 'running'}
    <span class="mk tile azure" style="--s:{side}px" aria-hidden="true"><span class="ring"></span></span>
  {:else if kind === 'unread'}
    <span class="mk dotcol" style="--s:{side}px" aria-hidden="true"><span class="udot"></span></span>
  {/if}
{/snippet}

<!-- What a closed machine or folder hides: the bell, the ring and the dot,
     each with how many, only where there are any. -->
{#snippet rollup(r: Rollup)}
  {#if anyRollup(r)}
    <span class="rollup" aria-label="{r.ask} need you, {r.run} working, {r.unread} unread">
      {#if r.ask}<span class="ru"><span class="mk tile peach small"><Glyph name="bell-s" size={13} /></span><span class="rn">{r.ask}</span></span>{/if}
      {#if r.run}<span class="ru"><span class="mk tile azure small"><span class="ring sm"></span></span><span class="rn">{r.run}</span></span>{/if}
      {#if r.unread}<span class="ru"><span class="dotcol rd"><span class="udot"></span></span><span class="rn">{r.unread}</span></span>{/if}
    </span>
  {/if}
{/snippet}

{#snippet brand(m: { color: string; d: string; label: string }, size = 12)}
  <svg
    class="mark"
    width={size}
    height={size}
    viewBox="0 0 24 24"
    style="color:{m.color}"
    aria-label={m.label}><path fill="currentColor" d={m.d} /></svg>
{/snippet}

<!-- A row's guides (the desktop's sessions.rs `guides`): a 1px line down each
     level that runs on past the row, and an elbow 10 across at the row's
     middle joining it to its parent's line, from a little above for a first
     child. -->
{#snippet guides(r: TreeRow<Item>)}
  {#each r.rails as goesOn, j (j)}
    {#if goesOn}<span class="gl" style="left:{j * 24 + 18}px"></span>{/if}
    {#if j + 1 === r.depth}<span class="elbow" class:first={r.first} style="left:{j * 24 + 18}px"></span>{/if}
  {/each}
{/snippet}

{#snippet liveRow(m: TaggedMeta, heading: string, node: { handoff: boolean; branch?: string; folderBranch?: string } | null)}
  {@const st = stateful(m)}
  {@const working = isWorking(st)}
  {@const awaiting = isAwaiting(st)}
  {@const agents = app.liveAgents(m)}
  {@const isCurrent = app.activeId === m.id && app.activeMachineId === m.machineId}
  <!-- The attention model: a working row RECEDES (there is nothing for you in
       it until it stops) and the prominence goes to the one that finished while
       you were away. Woke is a session back from a snooze. -->
  {@const seenAt = visited.at(m.machineId, m.id)}
  {@const attention = { state: st.state, turn_ended_at: m.turn_ended_at }}
  {@const doneUnread = isUnreadDone(attention, seenAt)}
  {@const woke = isWoke({ ...m, state: st.state }, nowSlow)}
  {@const receding = recedes(attention, seenAt, isCurrent)}
  {@const kind = markOf({ awaiting, running: working || agents > 0, working, unread: doneUnread, live: true })}
  {@const proj = projectOf(m, heading)}
  {@const whereRaw = whereOf(m)}
  {@const where = whereRaw && whereRaw !== node?.branch && whereRaw !== node?.folderBranch && whereRaw !== (node?.folderBranch ?? '').replace(/^kunai\//, '') ? whereRaw : ''}
  {@const bm = markFor(m.cli)}
  <div
    class="row"
    class:current={isCurrent}
    class:loud={awaiting || working || doneUnread || woke}
    class:receding
    class:twoline={!!node?.branch}
    class:marked={!!kind}
  >
    <button class="hit" onclick={() => app.open(m.machineId, m.id)} title={shortName(m)}>
      {@render mark(kind)}
      <span class="tcol">
        <span class="tline">
          <span class="tname">{shortName(m)}</span>
          {#if proj}<span class="where">{proj}</span>{/if}
          {#if where}<span class="where mono">{where}</span>{/if}
          {#if !node?.handoff && bm.label !== 'Claude'}{@render brand(bm)}{/if}
        </span>
        {#if node?.branch}<span class="bline mono"><Glyph name="git" size={13} />{node.branch}</span>{/if}
      </span>
      <span class="trail">
        {#if node?.handoff}<span class="prov">{m.delegate?.account || m.cli || 'Claude'}</span>{/if}
        <span class="tail">
          {#if awaiting}
            <span class="needs">Needs you</span>
          {:else if working}
            {#if agents > 0}<span class="note">{agentsLabel(agents)}</span>{/if}
            {#if app.liveTurnStart(m)}<span class="mono time" class:wide={node?.handoff}>{clock(now - app.liveTurnStart(m))}</span>{/if}
          {:else if agents > 0}
            <!-- The turn is over and agents are still at it: they were sent to
                 the background. Not done, and not idle. -->
            <span class="note">{agentsLabel(agents)} in the background</span>
          {:else if woke}
            <span class="woke">Woke</span>
          {:else if doneUnread && m.turn_ended_at}
            <span class="mono time">{shortAgo(new Date(m.turn_ended_at).toISOString(), Math.max(now, nowSlow))}</span>
          {/if}
        </span>
      </span>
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

{#snippet pastRow(h: TaggedHistoryEntry, node: { handoff: boolean; branch?: string } | null)}
  <!-- A past session is its title alone; its age is in its tooltip. It dims
       past a day so brightness carries recency a second way. -->
  {@const woke = isWoke(h, nowSlow)}
  {@const isCurrent = app.activeId === h.id && app.activeMachineId === h.machineId}
  <div class="row past" class:current={isCurrent} class:stale={isStale(h.mtime) && !woke} class:loud={woke} class:twoline={!!node?.branch}>
    <button class="hit" onclick={() => resume(h)} disabled={!!resuming} title="{h.title} · {shortAgo(h.mtime)} ago">
      <span class="tcol">
        <span class="tline">
          <span class="tname">{resuming === h.id ? 'Resuming…' : h.title}</span>
          {#if h.repo && !sameDir(h.repo, h.cwd) && wtName(h) && wtName(h) !== h.title && wtName(h) !== node?.branch}
            <span class="where mono" title="On {h.branch} in {h.cwd}">{wtName(h)}</span>
          {/if}
        </span>
        {#if node?.branch}<span class="bline mono"><Glyph name="git" size={13} />{node.branch}</span>{/if}
      </span>
      <span class="trail">
        {#if node?.handoff}<span class="prov">{h.cli || 'Claude'}</span>{/if}
        <span class="tail">
          {#if woke}<span class="woke">Woke</span>{/if}
        </span>
      </span>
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

<!-- A pinned session: the pin, its workspace name or title, and its state on
     the right (a 20px tile while it works or waits). A plain row in the nav's
     shape, with no card and no edge. -->
{#snippet pinRow(machineId: string, id: string, label: string, kind: Mark, note: string, menu: Snippet, activate: () => void)}
  {@const isCurrent = app.activeId === id && app.activeMachineId === machineId}
  <div class="row pin" class:current={isCurrent}>
    <button class="hit" onclick={activate} disabled={!!resuming} title={label}>
      <span class="pcol"><Glyph name="pin" size={16.5} /></span>
      <span class="tname">{resuming === id ? 'Resuming…' : label}</span>
      <span class="trail">
        <span class="tail">
          {@render mark(kind === 'unread' ? null : kind, 20)}
          {#if note}<span class="pnote">{note}</span>{/if}
        </span>
      </span>
    </button>
    {@render menu()}
  </div>
{/snippet}

{#snippet snoozedRow(machineId: string, id: string, title: string, until: number, kind: 'live' | 'recent', activate: () => void)}
  <!-- Opening a snoozed session IS waking it: app.open clears the snooze, so
       there is no separate wake affordance on the row beyond the menu's. -->
  <div class="row past snz">
    <button class="hit" onclick={activate} disabled={!!resuming}>
      <span class="tcol"><span class="tline"><span class="tname">{resuming === id ? 'Resuming…' : title}</span></span></span>
      <span class="trail"><span class="tail"><span class="mono time">in {snoozeIn(until, nowSlow)}</span></span></span>
    </button>
    <SessionMenu {machineId} {id} {title} snoozedUntil={until} {kind} />
  </div>
{/snippet}

{#snippet machineRow(n: Extract<TreeRow<Item>['node'], { kind: 'machine' }>)}
  {@const off = n.reach === 'offline'}
  {@const word = n.reach === 'online' ? 'Online' : n.reach === 'checking' ? 'Checking' : 'Offline'}
  <div class="trow mrow" class:off>
    <button
      class="mhit"
      onclick={() => !off && setFold(n.key, !n.open)}
      disabled={off}
      aria-expanded={off ? undefined : n.open}
      title="{n.label} · {word}"
    >
      <span class="device">
        <Glyph name={n.laptop ? 'laptop' : 'server'} size={18} />
        <span class="reach {n.reach}" aria-label={word}></span>
      </span>
      <span class="mlabel">{n.self ? thisWord : n.label}</span>
      <span class="mtrail">
        {#if !n.open}{@render rollup(n.rollup)}{/if}
        {#if n.reach !== 'online'}<span class="mword">{word}</span>{/if}
        {#if !off}<span class="chev"><Glyph name={n.open ? 'down-c' : 'right-c'} size={14} /></span>{/if}
      </span>
    </button>
    {#if n.reach === 'online'}
      <!-- A new session on this machine: the New session screen, aimed here. -->
      <span class="tools">
        <button class="tool" onclick={() => app.launchAt(n.id)} aria-label="New session on {n.self ? thisWord : n.label}" title="New session on {n.label}">
          <Glyph name="plus" size={17} />
        </button>
      </span>
    {/if}
  </div>
{/snippet}

{#snippet folderRow(f: Folder<Item>, open: boolean)}
  {@const target = groupStartTarget(f)}
  {@const said = folderState(f)}
  <div class="trow frow" class:open class:named={f.named} class:menuon={folderMenu?.f.key === f.key}>
    <!-- The folder's icon is its toggle, open or closed, as in the desktop app:
         no caret. -->
    <button
      class="fhit"
      onclick={() => setFold(f.key, !open)}
      aria-expanded={open}
      aria-label="{f.label}{said ? `, ${said}` : ''}"
      title="{f.named ? 'Workspace' : f.other ? 'Sessions with no codebase of their own' : (target?.cwd ?? 'Project directory')}{said ? ` · ${said}` : ''}"
    >
      <span class="fglyph"><Glyph name={open ? 'browse' : 'folder'} size={17} /></span>
      <span class="glabel">{f.label}</span>
      <span class="ftrail">
        {#if !open}{@render rollup(f.rollup)}{/if}
        {#if f.branch && (open || !anyRollup(f.rollup))}<span class="fbranch mono"><Glyph name="git" size={13} /><span class="fbn">{f.branch}</span></span>{/if}
        <span class="count mono">{f.items.length}</span>
      </span>
    </button>
    <!-- What the folder offers, in place of its count on hover (always on a
         touch screen): a new session in it, and its menu. -->
    <span class="tools">
      {#if target}
        <button
          class="tool"
          disabled={starting[f.key]}
          onclick={() => startInGroup(f.key, target.machineId, target.cwd)}
          title="New session in {target.cwd}"
          aria-label="New session in {f.label}"
        >
          <Glyph name="plus" size={17} />
        </button>
      {/if}
      <button class="tool" onclick={(e) => openFolderMenu(e, f)} aria-label="More for {f.label}" aria-haspopup="menu" aria-expanded={folderMenu?.f.key === f.key}>
        <Glyph name="more" size={17} />
      </button>
    </span>
  </div>
{/snippet}

{#snippet navItem(label: string, tint: string, active: boolean, onclick: () => void, glyph: string, hint?: string, count?: number)}
  <button class="nav" class:on={active} {onclick} aria-current={active ? 'page' : undefined} aria-label={label}>
    <span class="tsq {tint}" aria-hidden="true"><Glyph name={glyph} size={glyph === 'plus-b' ? 18 : 16.5} /></span>
    <span class="nlbl">{label}</span>
    {#if hint}<span class="kbd">{hint}</span>{/if}
    {#if count}<span class="badge">{count}</span>{/if}
  </button>
{/snippet}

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

{#if folderMenu}
  {@const f = folderMenu.f}
  {@const target = groupStartTarget(f)}
  {@const past = pastOf(f).length}
  <button class="fscrim" onclick={() => (folderMenu = null)} aria-label="Close"></button>
  <div class="apop fmenu" role="menu" style="left:{folderMenu.x}px;top:{folderMenu.y}px">
    {#if target}
      <button class="aopt" role="menuitem" onclick={() => { folderMenu = null; startInGroup(f.key, target.machineId, target.cwd) }}>
        <Glyph name="plus-b" size={16} /><span class="aol">New session here</span>
      </button>
      {#if isRepo[target.cwd]}
        <button class="aopt two" role="menuitem" onclick={() => { folderMenu = null; openWorktree(f.key, target) }}>
          <Glyph name="tree" size={16} />
          <span class="aol">New worktree session<span class="aod">Another agent, no collisions: its own checkout of a branch.</span></span>
        </button>
      {/if}
    {/if}
    <button class="aopt" role="menuitem" onclick={() => { folderMenu = null; if (!showAll.has(f.key)) setFold(f.key, true); toggleShowAll(f.key) }}>
      <Glyph name="history" size={16} /><span class="aol">{showAll.has(f.key) ? 'Show fewer' : 'View all sessions'}</span>
    </button>
    {#if past > 0 && liveCountOf(f) === 0}
      <!-- Clearing a whole folder: only its past sessions, armed like the
           session Close action (one click says how many, a second inside
           three seconds deletes them), never offered while one is live. -->
      <div class="asep"></div>
      <button class="aopt danger" role="menuitem" class:armed={armedGroup === f.key} onclick={() => clearGroup(f)}>
        <Glyph name="trash" size={16} />
        <span class="aol">{armedGroup === f.key ? `Click again to delete ${past}` : `Delete ${past} past ${past === 1 ? 'session' : 'sessions'}`}</span>
      </button>
    {/if}
  </div>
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
        <Glyph name="panel" size={19} />
      </button>
    </div>
  </header>

  {#if app.showSettings}
    <!-- Settings swaps the sidebar for its own tree (S7): App, this machine,
         then every other machine, folded. -->
    <div class="list"><SettingsTree /></div>
  {:else}
  <!-- The nav: each item's glyph in a tinted tile of its own. -->
  <nav class="navs" aria-label="Sessions">
    {@render navItem('New session', 'clay', app.onHome && !app.showAllSessions, onNew, 'plus-b')}
    {@render navItem('Search', 'azure', searchShown, onSearch, 'search-b', searchKey)}
    <div class="needswrap">
      {@render navItem('Needs you', 'peach', needsOpen, onNeeds, 'bell-b', undefined, needsYou.length)}
      {#if needsOpen}
        <button class="fscrim" onclick={() => (needsOpen = false)} aria-label="Close"></button>
        <div class="apop needs" role="menu">
          {#if needsYou.length === 0}
            <p class="pnone">Nothing is waiting on you.</p>
          {/if}
          {#each needsYou as m (m.machineId + ':' + m.id)}
            <button
              class="aopt two"
              role="menuitem"
              onclick={() => {
                needsOpen = false
                app.open(m.machineId, m.id)
              }}
            >
              <span class="mk tile peach" style="--s:24px"><Glyph name="bell-s" size={14} /></span>
              <span class="aol">{shortName(m)}<span class="aod">{multi ? `${m.machineId === selfMachine?.id ? thisWord : machineLabel(m.machineId)} / ` : ''}{folderName(m)}</span></span>
            </button>
          {/each}
        </div>
      {/if}
    </div>
    {@render navItem('Reviews', 'violet', false, onReviews, 'eye-b')}
  </nav>

  {#if searchShown}
    <!-- Search and machine scope share one bar: both narrow the list. -->
    <div class="filterbar">
      <div class="fbar">
        <span class="mag"><Glyph name="search-b" size={15} /></span>
        <input type="search" placeholder="Search sessions" bind:value={q} bind:this={searchEl} onkeydown={onSearchKey} autocomplete="off" />
        {#if multi}
          <button class="scope" onclick={() => (filterOpen = !filterOpen)} aria-label="Filter by machine">
            <span class="fdot" class:live={currentFilter?.online}></span>
            <span class="mlabel2 mono">{currentFilter ? currentFilter.label : 'All'}</span>
            <span class="chev"><Glyph name="down-c" size={12} /></span>
          </button>
        {/if}
      </div>
      {#if multi && filterOpen}
        <button class="fscrim" onclick={() => (filterOpen = false)} aria-label="Close"></button>
        <div class="apop scopepop">
          <button class="aopt" class:on={app.machineFilter === 'all'} onclick={() => pickFilter('all')}>
            <span class="fdot"></span>
            <span class="aol mono">All machines</span>
            <span class="fcount">{app.sessions.length}</span>
          </button>
          {#each app.machines as m (m.id)}
            <button class="aopt" class:on={app.machineFilter === m.id} onclick={() => pickFilter(m.id)} title={m.url}>
              <span class="fdot" class:live={m.online}></span>
              <span class="aol mono">{m.label}</span>
              {#if activeCount(m.id)}<span class="fcount">{activeCount(m.id)}</span>{/if}
            </button>
          {/each}
        </div>
      {/if}
    </div>
  {/if}

  <!-- The rule under the nav runs the sidebar's full width, the same device as
       the foot's. -->
  <div class="navrule"></div>

  <div class="list">
    <div class="homewrap"><Home compact /></div>

    {#if app.listError}
      <p class="note mono">{app.listError}</p>
    {/if}

    {#if pinnedActive.length || pinnedRecent.length}
      <!-- Pins are a priority list across everything, so they stay one list
           above the tree. -->
      <div class="pins">
        {#each pinnedActive as m (m.machineId + ':' + m.id)}
          {@const st = stateful(m)}
          {@const agents = app.liveAgents(m)}
          {#snippet menu()}
            <SessionMenu machineId={m.machineId} id={m.id} title={shortName(m)} pinned={m.pinned} workspace={m.workspace ?? ''} projects={m.projects ?? 0} snoozedUntil={m.snoozed_until ?? 0} kind="live" />
          {/snippet}
          {@render pinRow(
            m.machineId,
            m.id,
            m.workspace?.trim() || shortName(m),
            markOf({ awaiting: isAwaiting(st), running: isWorking(st), working: isWorking(st), live: true }),
            agents > 0 ? agentsLabel(agents) : isAwaiting(st) ? 'Needs you' : '',
            menu,
            () => app.open(m.machineId, m.id),
          )}
        {/each}
        {#each pinnedRecent as h (h.machineId + ':' + h.id)}
          {#snippet menu()}
            <SessionMenu machineId={h.machineId} id={h.id} title={h.title} pinned={h.pinned} workspace={h.workspace ?? ''} snoozedUntil={h.snoozed_until ?? 0} kind="recent" />
          {/snippet}
          {@render pinRow(h.machineId, h.id, h.workspace?.trim() || h.title, null, shortAgo(h.mtime), menu, () => resume(h))}
        {/each}
      </div>
    {/if}

    <div class="tree" role="tree" aria-label="Sessions by machine and folder">
      {#each rows as r, i (r.node.kind === 'session' ? `s:${r.node.item.kind}:${r.node.item.machineId}:${r.node.item.kind === 'live' ? r.node.item.m.id : r.node.item.h.id}` : `${r.node.kind}:${r.node.key}:${i}`)}
        {@const n = r.node}
        <div
          class="tr {n.kind}"
          class:gap={i > 0 && r.depth === 0}
          class:twoline={n.kind === 'session' && !!n.branch}
          role="treeitem"
          aria-level={r.depth + 1}
          aria-selected={false}
        >
          {@render guides(r)}
          <div class="tc" style="padding-left:{r.depth * 24}px">
            {#if n.kind === 'machine'}
              {@render machineRow(n)}
            {:else if n.kind === 'folder'}
              {@render folderRow(n.folder, n.open)}
            {:else if n.kind === 'session'}
              {@const fb = rows.slice(0, i).reverse().find((x) => x.node.kind === 'folder')}
              {@const folderBranch = fb && fb.node.kind === 'folder' ? fb.node.folder.branch : undefined}
              {#if n.item.kind === 'live'}
                {@render liveRow(n.item.m, folderLabelOf(n.item), { handoff: n.handoff, branch: n.branch, folderBranch })}
              {:else}
                {@render pastRow(n.item.h, { handoff: n.handoff, branch: n.branch })}
              {/if}
            {:else}
              {@const key = n.key}
              <button class="trow more" onclick={() => toggleShowAll(key)}>
                {n.all ? 'Show fewer' : `${n.hidden} more`}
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
        <Glyph name={snoozeOpen ? 'down-c' : 'right-c'} size={14} />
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

    {#if viewAll && app.history.length > 0}
      <!-- Everything past the newest RECENT_MAX, searchable and paginated. -->
      <button class="older" onclick={() => app.openAllSessions()}>Every past session, searchable</button>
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

  <!-- The history button stays in reach under the list: every group open with
       nothing held back, or back to how it was. -->
  {#if app.sessions.length > 0 || app.history.length > 0}
    <button class="viewall" onclick={toggleViewAll} aria-pressed={viewAll}>
      <Glyph name="history" size={17} />
      {viewAll ? 'Show fewer' : 'View all sessions'}
    </button>
  {/if}

  <!-- An available update, a version check that could not run, and the push
       switch sit above the foot, because the sidebar is the only chrome that is
       always on screen. ONE update row, however many machines are behind. -->
  {#if outdatedMachines.length || app.versionCheckFailed || notifHint || (notif !== 'unsupported' && notif !== 'granted')}
    <div class="notes">
      {#if outdatedMachines.length}
        <UpdateNudge machines={outdatedMachines} />
      {/if}
      {#if !outdatedMachines.length && app.versionCheckFailed}
        <!-- A check that could not run has to say so: showing nothing is exactly
             what "you are up to date" looks like. -->
        <p class="ufail mono" title={app.versionCheckFailed}>{app.versionCheckFailed}</p>
      {/if}
      {#if notifHint}<p class="hint">{notifHint}</p>{/if}
      {#if notif !== 'unsupported' && notif !== 'granted'}
        <button class="notif" onclick={toggleNotif}>
          <span class="ndot"></span>
          Enable notifications
        </button>
      {/if}
    </div>
  {/if}

  <div class="foot">
    <!-- Usage and Settings side by side, then the account new work runs on,
         full width, with the machine beside it. Accounts, Providers and
         Channels are pages of Settings (and the account row opens Accounts). -->
    <div class="footnav">
      <div class="fcol">{@render navItem('Usage', 'mint', app.showUsage, () => app.openUsage(), 'usage-b')}</div>
      <div class="fcol">{@render navItem('Settings', 'grey', app.showSettings && app.settingsSection !== 'accounts', () => app.openSettings(), 'settings-b')}</div>
    </div>
    <!-- Which account new work runs on, its machine, and how much of its 5-hour
         window is gone; it opens the accounts. -->
    <button
      class="nav account"
      class:on={app.showSettings && app.settingsSection === 'accounts'}
      aria-current={app.showSettings && app.settingsSection === 'accounts' ? 'page' : undefined}
      onclick={() => app.openAccounts()}
      title="Accounts"
      aria-label="Accounts"
    >
      <span class="tsq rose" aria-hidden="true">{@render brand(markFor(account), 18)}</span>
      <span class="acct">
        <span class="aname">{accountName}</span>
        {#if selfMachine}<span class="amach" class:offl={!selfMachine.online}>{selfMachine.stats?.hostname || selfMachine.label}{selfMachine.online ? '' : ' offline'}</span>{/if}
        {#if accountUsed !== null}<span class="aq mono">{Math.round(accountUsed)}% of 5h</span>{/if}
      </span>
      <span class="aswitch"><Glyph name="switch" size={15} /></span>
    </button>
  </div>
  {/if}
</div>

<style>
  /* The sidebar, in the desktop app's shape and palette (theme.rs astra()):
     288 wide, the serif wordmark, the tinted-tile nav, the machine > folder >
     session tree with curved guides, and Usage, Settings and the account
     under a rule at the foot. */
  .sb {
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--a-side);
    color: var(--a-ink);
    letter-spacing: -0.16px;
    /* Rows are taller on a touch screen, where 40px is the floor for
       something a finger has to hit. --mid is where an elbow meets a row. */
    --navh: 35px;
    --mh: 32px;
    --fh: 28px;
    --sh: 29px;
    --mid: 14px;
  }
  @media (pointer: coarse), (max-width: 860px) {
    .sb {
      --navh: 44px;
      --mh: 44px;
      --fh: 44px;
      --sh: 44px;
      --mid: 22px;
    }
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: var(--safe-top) 12px 0 18px;
    min-height: calc(var(--safe-top) + 52px);
    flex: none;
  }
  .wm {
    padding-top: 4px;
    font-family: var(--serif);
    font-weight: 500;
    font-size: 23px;
    letter-spacing: -0.8px;
    color: var(--a-ink);
    line-height: 24px;
    -webkit-text-stroke: 0.3px currentColor;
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
    width: 30px;
    height: 30px;
    border-radius: 7px;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--a-soft);
  }
  .icon:hover {
    background: var(--a-hover);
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

  /* --- the nav: tinted tiles -------------------------------------------- */
  .navs {
    flex: none;
    display: flex;
    flex-direction: column;
    padding: 0 10px;
  }
  .nav {
    width: 100%;
    height: var(--navh);
    display: flex;
    align-items: center;
    gap: 11px;
    padding: 0 10px 0 7px;
    border-radius: 7px;
    font-size: 14px;
    line-height: 18px;
    font-weight: 500;
    color: var(--a-ink);
    text-align: left;
  }
  .nav:hover {
    background: var(--a-hover);
  }
  /* Where you are: the nav ground and a heavier label. New session is where
     you are on the New session screen, which on a phone is the sidebar itself,
     so there it never reads as selected. */
  .nav.on {
    background: var(--a-nav);
    font-weight: 600;
  }
  @media (max-width: 860px) {
    .navs .nav.on {
      background: none;
      font-weight: 500;
    }
  }
  .nlbl {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .kbd {
    flex: none;
    font-size: 12.5px;
    font-weight: 500;
    color: var(--a-muted);
  }
  @media (pointer: coarse), (max-width: 860px) {
    .kbd {
      display: none;
    }
  }
  .tsq {
    flex: none;
    width: 24px;
    height: 24px;
    border-radius: 7px;
    display: grid;
    place-items: center;
  }
  .tsq.clay {
    background: var(--a-clay);
    color: #ffffff;
  }
  .tsq.azure {
    background: var(--a-azure-bg);
    color: var(--a-azure);
  }
  .tsq.peach {
    background: var(--a-peach-bg);
    color: var(--a-peach);
  }
  .tsq.violet {
    background: var(--a-violet-bg);
    color: var(--a-violet);
  }
  .tsq.mint {
    background: var(--a-mint-bg);
    color: var(--a-mint);
  }
  .tsq.grey {
    background: var(--a-grey-bg);
    color: var(--a-grey);
  }
  .tsq.rose {
    background: var(--a-rose-bg);
  }
  /* The red count on Needs you: the one loud thing in the nav. */
  .badge {
    flex: none;
    min-width: 19px;
    height: 18px;
    padding: 0 5px;
    border-radius: 7px;
    background: var(--a-badge);
    color: #ffffff;
    font-size: 11.5px;
    font-weight: 600;
    display: grid;
    place-items: center;
    letter-spacing: 0;
  }
  .needswrap {
    position: relative;
  }
  .navrule {
    flex: none;
    margin-top: 9px;
    border-top: 1px solid var(--a-rule);
  }

  /* --- popovers: the desktop's (astrapop.rs) ----------------------------- */
  .fscrim {
    position: fixed;
    inset: 0;
    z-index: 30;
    cursor: default;
  }
  .apop {
    position: absolute;
    z-index: 31;
    padding: 6px;
    background: var(--a-surface);
    border: 1px solid var(--a-edge);
    border-radius: 13px;
    box-shadow: var(--a-float);
    color: var(--a-ink);
    max-height: 60vh;
    overflow-y: auto;
    letter-spacing: -0.16px;
  }
  .apop.needs {
    top: calc(100% + 4px);
    left: 0;
    right: 0;
  }
  @media (min-width: 861px) {
    /* Beside the sidebar, level with the row, as the desktop opens it. */
    .apop.needs {
      top: -5px;
      left: calc(100% + 16px);
      right: auto;
      width: 332px;
    }
  }
  .apop.fmenu {
    position: fixed;
    width: 232px;
    z-index: 41;
  }
  .apop.scopepop {
    top: calc(100% + 2px);
    left: 10px;
    right: 10px;
  }
  .aopt {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 34px;
    padding: 7px 10px;
    border-radius: 7px;
    font-size: 13.5px;
    line-height: 20px;
    font-weight: 500;
    color: var(--a-ink);
    text-align: left;
  }
  .aopt :global(.glyph) {
    color: var(--a-muted);
  }
  .aopt:hover,
  .aopt.on {
    background: var(--a-hover);
  }
  .aopt.two {
    min-height: 50px;
  }
  .aol {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .aod {
    font-size: 12px;
    line-height: 17px;
    font-weight: 400;
    color: var(--a-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .aopt.danger,
  .aopt.danger :global(.glyph) {
    color: var(--a-danger);
  }
  .aopt.danger.armed {
    background: color-mix(in srgb, var(--a-danger) 12%, transparent);
    font-weight: 600;
  }
  .asep {
    height: 1px;
    margin: 5px 4px;
    background: var(--a-pop-rule);
  }
  .pnone {
    margin: 0;
    padding: 9px 10px;
    font-size: 13px;
    color: var(--a-muted);
  }
  .fcount {
    flex: none;
    color: var(--a-muted);
    font-size: 11px;
  }

  /* --- search ------------------------------------------------------------- */
  .filterbar {
    position: relative;
    flex: none;
    padding: 6px 10px 0;
  }
  .fbar {
    display: flex;
    align-items: center;
    gap: 9px;
    height: 36px;
    padding: 0 5px 0 11px;
    background: var(--a-surface);
    border: 1px solid var(--a-line);
    border-radius: 10px;
    color: var(--a-muted);
  }
  .fbar:focus-within {
    border-color: var(--a-edge);
  }
  .mag {
    flex: none;
    display: flex;
    color: var(--a-azure);
  }
  .fbar input {
    flex: 1;
    min-width: 0;
    background: none;
    border: none;
    outline: none;
    padding: 0;
    font-size: 14px;
    color: var(--a-ink);
  }
  .fbar input::placeholder {
    color: var(--a-placeholder);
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
    border-left: 1px solid var(--a-line);
    color: var(--a-soft);
    font-size: 12px;
  }
  .scope:hover {
    color: var(--a-ink);
  }
  .mlabel2 {
    min-width: 0;
    max-width: 82px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .chev {
    flex: none;
    display: flex;
    color: var(--a-muted);
  }
  .fdot {
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--a-ring);
  }
  .fdot.live {
    background: var(--a-online);
  }

  /* --- the list ----------------------------------------------------------- */
  .list {
    flex: 1;
    /* Without min-height:0 a flex scroll-child can refuse to shrink and overflow
       under the footer (seen on iOS). Only the pins and the tree scroll, with
       no gutter reserved for the scrollbar. */
    min-height: 0;
    overflow-y: auto;
    scrollbar-width: thin;
    padding: 0 10px 8px;
  }
  /* The New session screen lives in the main pane on a wide screen; on a phone
     the sidebar IS the home screen, so it renders here. */
  .homewrap {
    display: none;
  }
  @media (max-width: 860px) {
    .homewrap {
      display: block;
      padding: 12px 2px 14px;
    }
  }
  .note {
    margin: 6px 8px;
    font-size: 12px;
    color: var(--a-muted);
  }
  .pins {
    padding: 6px 0 7px;
  }
  .tree {
    padding-top: 2px;
  }

  /* A tree row: its guides, then its content at its indent. */
  .tr {
    position: relative;
    height: var(--sh);
  }
  .tr.machine {
    height: var(--mh);
  }
  .tr.folder,
  .tr.more {
    height: var(--fh);
  }
  .tr.session.twoline {
    height: calc(var(--sh) + 16px);
  }
  .tr.gap {
    margin-top: 6px;
  }
  .tc {
    position: relative;
    height: 100%;
    min-width: 0;
  }
  .gl {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 1px;
    background: var(--a-guide);
    pointer-events: none;
  }
  /* The elbow: down from the top (a first child's from 3 above it), a 6px
     corner, 10 across at the row's middle. */
  .elbow {
    position: absolute;
    top: 0;
    width: 10px;
    height: calc(var(--mid) + 1px);
    border-left: 1px solid var(--a-guide);
    border-bottom: 1px solid var(--a-guide);
    border-bottom-left-radius: 6px;
    pointer-events: none;
  }
  .elbow.first {
    top: -3px;
    height: calc(var(--mid) + 4px);
  }

  .trow {
    position: relative;
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    border-radius: 7px;
    text-align: left;
  }
  /* A row's actions, 24px targets 4 in from its right edge, in place of its
     trailing words on hover (always shown on a touch screen). */
  .tools {
    position: absolute;
    right: 4px;
    top: 50%;
    transform: translateY(-50%);
    display: flex;
    gap: 1px;
    visibility: hidden;
  }
  .tool {
    width: 24px;
    height: 24px;
    border-radius: 6px;
    display: grid;
    place-items: center;
    color: var(--a-soft);
  }
  .tool:hover,
  .tool:focus-visible {
    background: var(--a-hover);
  }
  .tool:disabled {
    opacity: 0.5;
  }
  @media (hover: hover) and (pointer: fine) {
    .trow:hover .tools,
    .trow:focus-within .tools,
    .frow.menuon .tools {
      visibility: visible;
    }
    .mrow:hover .mtrail,
    .mrow:focus-within .mtrail,
    .frow:hover .ftrail,
    .frow:focus-within .ftrail,
    .frow.menuon .ftrail {
      visibility: hidden;
    }
  }
  @media (hover: none), (pointer: coarse) {
    .tools {
      visibility: visible;
    }
    .tool {
      width: 36px;
      height: 36px;
    }
    .frow .count,
    .mrow .chev {
      display: none;
    }
    .mrow:not(.off) .mtrail {
      margin-right: 40px;
    }
    .frow .ftrail {
      margin-right: 76px;
    }
  }

  /* A machine: its device with the reach dot on its corner, its name, and on
     the right what a closed one hides, "Checking" or "Offline", and its
     chevron. Offline is one muted line that does nothing. */
  .mrow:not(.off):hover {
    background: var(--a-hover);
  }
  .mhit {
    flex: 1;
    min-width: 0;
    height: 100%;
    display: flex;
    align-items: center;
    gap: 11px;
    padding: 0 10px;
    border-radius: 7px;
    font-size: 14.5px;
    line-height: 18px;
    font-weight: 600;
    color: var(--a-ink);
    text-align: left;
  }
  .mhit:disabled {
    cursor: default;
  }
  .mrow.off .mhit {
    font-weight: 400;
    color: var(--a-muted);
  }
  .device {
    position: relative;
    flex: none;
    width: 18px;
    height: 18px;
    color: var(--a-soft);
  }
  .mrow.off .device {
    color: var(--a-muted);
  }
  /* The reach dot: green answering, grey being asked, a hollow ring
     offline, haloed in the sidebar's own colour. */
  .reach {
    position: absolute;
    right: -3.5px;
    bottom: -1.5px;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    border: 1.5px solid var(--a-side);
    background: var(--a-online);
  }
  .reach.checking {
    background: var(--a-ring);
  }
  .reach.offline {
    background: var(--a-side);
    box-shadow: inset 0 0 0 1.4px var(--a-ring);
  }
  .mlabel {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .mtrail {
    flex: none;
    display: flex;
    align-items: center;
    gap: 11px;
  }
  .mword {
    font-size: 12px;
    font-weight: 400;
    color: var(--a-muted);
    letter-spacing: 0;
  }

  /* A folder: open or closed, its name, then a branch its work shares (or,
     closed, what it hides) and its count. */
  .frow:hover,
  .frow.menuon {
    background: var(--a-hover);
  }
  .fhit {
    flex: 1;
    min-width: 0;
    height: 100%;
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 0 10px;
    border-radius: 7px;
    font-size: 13.5px;
    line-height: 18px;
    font-weight: 500;
    color: var(--a-soft);
    text-align: left;
  }
  .frow.open .fhit {
    color: var(--a-ink);
  }
  .fglyph {
    flex: none;
    display: flex;
    color: var(--a-muted);
  }
  .glabel {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .frow.named .glabel {
    font-style: italic;
  }
  .ftrail {
    flex: 0 1 auto;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 3px;
  }
  .ftrail > :global(.rollup) {
    margin-right: 5px;
    gap: 8px;
  }
  .fbranch {
    min-width: 0;
    max-width: 130px;
    display: flex;
    align-items: center;
    gap: 4px;
    margin-right: 5px;
    font-size: 11.5px;
    font-weight: 400;
    letter-spacing: -0.3px;
    color: var(--a-muted);
  }
  .fbn {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .count {
    flex: none;
    min-width: 14px;
    text-align: center;
    font-size: 11.5px;
    font-weight: 400;
    letter-spacing: -0.3px;
    color: var(--a-muted);
  }

  /* Totals of what a closed row hides. */
  .rollup {
    flex: none;
    display: flex;
    align-items: center;
    gap: 11px;
  }
  .ru {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .rn {
    font-family: var(--mono);
    font-size: 11px;
    font-weight: 400;
    color: var(--a-soft);
  }

  /* "N more" under a folder's first few, or "Show fewer". */
  .more {
    padding: 0 10px;
    font-size: 12px;
    color: var(--a-muted);
    letter-spacing: 0;
  }
  .more:hover {
    background: var(--a-hover);
    color: var(--a-soft);
  }

  /* A session: its mark, its title, the account names of a handoff, and
     "Needs you", a clock or an age. History is its title alone. */
  .row {
    position: relative;
    display: flex;
    align-items: center;
    height: 100%;
    border-radius: 7px;
    border: 1px solid transparent;
  }
  .row:hover {
    background: var(--a-hover);
  }
  .row.current {
    background: var(--a-sel);
    border-color: var(--a-sel-edge);
  }
  .hit {
    flex: 1;
    min-width: 0;
    height: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 10px 0 11px;
    font-size: 13px;
    line-height: 18px;
    color: var(--a-soft);
    text-align: left;
  }
  .row.marked .hit {
    padding-left: 7px;
  }
  .hit:disabled {
    cursor: default;
  }
  .mk {
    flex: none;
    width: var(--s, 21px);
    height: var(--s, 21px);
    display: grid;
    place-items: center;
  }
  .mk.tile {
    border-radius: 6px;
  }
  .mk.peach {
    background: var(--a-peach-bg);
    color: var(--a-peach);
  }
  .mk.azure {
    background: var(--a-azure-bg);
    color: var(--a-blue);
  }
  .mk.small {
    width: 18px;
    height: 18px;
    border-radius: 5px;
  }
  .dotcol.rd {
    width: 10px;
    display: grid;
    place-items: center;
  }
  .udot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--a-blue);
  }
  /* The working ring: the running blue at 24% for the track, solid for a
     quarter, turning once a second. */
  .ring {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    border: 2px solid color-mix(in srgb, var(--a-blue) 24%, transparent);
    border-top-color: var(--a-blue);
    border-right-color: var(--a-blue);
    transform: rotate(-22deg);
    animation: ring 1s linear infinite;
  }
  .ring.sm {
    width: 10px;
    height: 10px;
    border-width: 1.7px;
  }
  @keyframes ring {
    from {
      transform: rotate(-22deg);
    }
    to {
      transform: rotate(338deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .ring {
      animation: none;
    }
  }
  .tcol {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .tline {
    display: flex;
    align-items: center;
    min-width: 0;
  }
  .tname {
    flex: 0 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* Live (working or waiting) and unread rows read medium in ink; history
     regular in the softer tone. A working row nobody needs to look at yet
     recedes a step. */
  .row.loud .tname,
  .row.current .tname {
    color: var(--a-ink);
    font-weight: 500;
    letter-spacing: -0.22px;
  }
  .row.receding .tname {
    color: var(--a-soft);
  }
  .row.past:hover .tname {
    color: var(--a-ink);
  }
  .row.stale .tname {
    color: var(--a-muted);
  }
  .bline {
    display: flex;
    align-items: center;
    gap: 4px;
    font-size: 11.5px;
    line-height: 16px;
    color: var(--a-muted);
    letter-spacing: -0.3px;
    white-space: nowrap;
    overflow: hidden;
  }
  .where {
    flex: 0 1 auto;
    min-width: 0;
    margin-left: 7px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 11px;
    color: var(--a-muted);
  }
  .mark {
    flex: none;
    margin-left: 6px;
  }
  .tsq .mark {
    margin: 0;
  }
  .trail {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    margin-left: auto;
  }
  .prov {
    font-size: 11.5px;
    color: var(--a-muted);
    letter-spacing: 0;
  }
  .tail {
    display: flex;
    align-items: center;
    gap: 6px;
    white-space: nowrap;
    letter-spacing: 0;
  }
  .needs {
    font-size: 11.5px;
    font-weight: 500;
    color: var(--a-peach);
  }
  .woke {
    font-size: 12px;
    font-weight: 500;
    color: var(--busy);
  }
  .note,
  .pnote {
    font-size: 12px;
    color: var(--a-muted);
  }
  .pnote {
    font-size: 12.5px;
    font-weight: 500;
  }
  .time {
    font-size: 11.5px;
    letter-spacing: -0.3px;
    color: var(--a-muted);
  }
  .time.wide {
    min-width: 32px;
    text-align: right;
  }
  /* The per-row menu (SessionMenu). With a pointer it waits for hover and
     takes the trailing words' place; on a touch screen it rests visible, in
     the row's own flow, at a size a finger can hit. */
  .row:hover :global(.trigger),
  .row:focus-within :global(.trigger) {
    opacity: 1;
  }
  .row :global(.wrap.wrap) {
    right: 4px;
    margin-top: -13px;
  }
  @media (hover: hover) and (pointer: fine) {
    .row:hover .trail .tail,
    .row:has(:global(.wrap.open)) .trail .tail {
      visibility: hidden;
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
  /* A row whose menu is open keeps the hover ground and lifts into its own
     layer so its dropdown paints above the rows below it. */
  .row:has(:global(.wrap.open)) {
    background: var(--a-hover);
    z-index: 20;
  }
  .tr:has(:global(.wrap.open)) {
    z-index: 20;
  }

  /* A pinned session: a row in the nav's shape. */
  .row.pin {
    height: var(--navh);
    border: none;
  }
  .row.pin.current {
    background: var(--a-sel);
  }
  .row.pin .hit {
    gap: 11px;
    padding: 0 10px 0 7px;
    font-size: 14px;
    font-weight: 500;
    color: var(--a-ink);
  }
  .pcol {
    flex: none;
    width: 24px;
    display: grid;
    place-items: center;
    color: var(--a-muted);
  }
  .row.pin .tname {
    flex: 1;
  }

  /* The snoozed shelf's heading. */
  .snhead {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    height: 28px;
    padding: 0 10px;
    margin-top: 12px;
    border-radius: 7px;
    font-size: 12.5px;
    color: var(--a-muted);
    text-align: left;
  }
  .snhead:hover {
    background: var(--a-hover);
    color: var(--a-soft);
  }
  .sncount {
    font-size: 11.5px;
  }
  .snz {
    height: var(--sh);
  }
  .older {
    width: 100%;
    display: block;
    min-height: 28px;
    padding: 4px 10px;
    margin-top: 6px;
    border-radius: 7px;
    color: var(--a-muted);
    font-size: 12px;
    text-align: left;
  }
  .older:hover {
    background: var(--a-hover);
    color: var(--a-soft);
  }
  .empty {
    text-align: left;
    padding: 18px 10px 0;
  }
  .e1 {
    font-size: 13.5px;
    color: var(--a-ink);
    margin: 0 0 3px;
  }
  .e2 {
    font-size: 12.5px;
    color: var(--a-muted);
    margin: 0;
    line-height: 1.5;
  }

  /* View all sessions, pinned under the list. */
  .viewall {
    flex: none;
    display: flex;
    align-items: center;
    gap: 13px;
    height: 31px;
    margin: 2px 10px 5px;
    padding-left: 11px;
    border-radius: 7px;
    font-size: 13px;
    font-weight: 500;
    color: var(--a-soft);
    text-align: left;
  }
  .viewall:hover {
    background: var(--a-hover);
  }

  /* --- above the foot ------------------------------------------------------ */
  .notes {
    flex: none;
    padding: 0 10px 4px;
  }
  .hint {
    margin: 4px 8px;
    font-size: 12px;
    color: var(--a-muted);
    line-height: 1.5;
  }
  /* Quiet: a version check that could not run is an answer that has not
     arrived, not an error. */
  .ufail {
    margin: 4px 8px;
    font-size: 10.5px;
    color: var(--a-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .notes > :global(.nudge) {
    margin-bottom: 4px;
  }
  .notif {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 28px;
    padding: 0 11px;
    color: var(--a-muted);
    font-size: 12px;
    border-radius: 7px;
  }
  .notif:hover {
    color: var(--a-ink);
    background: var(--a-hover);
  }
  .ndot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--busy);
  }

  /* --- the foot ----------------------------------------------------------- */
  .foot {
    flex: none;
    position: relative;
    z-index: 2;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 5px 10px calc(var(--safe-bottom) + 8px);
    border-top: 1px solid var(--a-rule);
  }
  .footnav {
    display: flex;
  }
  .fcol {
    flex: 1;
    min-width: 0;
  }
  .footnav .nav {
    gap: 10px;
    font-size: 13.5px;
  }
  .nav.account {
    height: 37px;
    gap: 10px;
    font-size: 13.5px;
  }
  .acct {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: baseline;
    gap: 8px;
    white-space: nowrap;
    overflow: hidden;
  }
  .aname {
    flex: none;
  }
  .amach {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: 12.5px;
    font-weight: 400;
    color: var(--a-muted);
  }
  .amach.offl {
    color: var(--busy);
  }
  .aq {
    flex: none;
    margin-left: auto;
    font-size: 11px;
    color: var(--a-muted);
    letter-spacing: 0;
  }
  .aswitch {
    flex: none;
    display: flex;
    color: var(--a-muted);
  }

  /* On a phone the sidebar is the whole screen and scrolls as one page: the
     nav, the launcher and the tree together, so the tree is never squeezed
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
    .navrule {
      display: none;
    }
    .foot {
      position: sticky;
      bottom: 0;
      margin-top: auto;
      flex-direction: row;
      gap: 4px;
      background: var(--a-side);
      padding: 4px 8px calc(var(--safe-bottom) + 6px);
    }
    .footnav {
      flex: 2;
      gap: 4px;
    }
    .foot .nav {
      justify-content: center;
      gap: 8px;
      padding: 0 6px;
    }
    .foot .nlbl {
      flex: 0 1 auto;
    }
    .nav.account {
      flex: 1;
      height: var(--navh);
    }
    .acct {
      flex: 0 1 auto;
    }
    .aq,
    .amach,
    .aswitch {
      display: none;
    }
  }
</style>
