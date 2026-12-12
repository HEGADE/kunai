<script lang="ts">
  import { app } from '../lib/app.svelte'
  import { getProviderModels, uploadFile, usage } from '../lib/api'
  import { fetchQuery, keys, peek, SLOW_TTL, USAGE_TTL } from '../lib/query.svelte'
  import type { Attachment, PermissionMode, Usage, UsageWindow } from '../lib/types'
  import { MODELS, EFFORTS, DEFAULT_MODEL, DEFAULT_EFFORT, modelOptionLabel, effortLabel } from '../lib/models'
  import { PERMISSION_MODES, BYPASS, permissionLabel } from '../lib/permissions'
  import { chosenCli, isProvider, providerModelChoices, providerModelToSend } from '../lib/spawnoptions'
  import { inMachineOrder, type Reach } from '../lib/sidebarTree'
  import { markFor } from '../lib/providerMarks'
  import Glyph from './Glyph.svelte'
  import Hint from './Hint.svelte'
  import { noWorktree, worktreeBranches, type BranchList, type WorktreeChoice } from '../lib/worktrees'
  import Schedules from './Schedules.svelte'
  import PullRequests from './PullRequests.svelte'
  import WorktreeChoicePicker from './WorktreeChoice.svelte'
  import ElsewhereChoice from './ElsewhereChoice.svelte'

  let { compact = false }: { compact?: boolean } = $props()

  // Which machine's stats to show. '' = the hub/self. Lets you inspect any
  // machine in the fleet by clicking its tab.
  let picked = $state('')
  const multi = $derived(app.machines.length > 1)
  const sel = $derived(
    app.machines.find((m) => m.id === picked) ??
      app.machines.find((m) => m.self) ??
      app.machines[0] ??
      null,
  )
  const st = $derived(sel?.stats ?? null)
  // The repositories this machine has open, which is exactly the set a review
  // can run against: reviewing needs a real checkout to build a worktree from.
  // Derived from the sessions and history kunai already has rather than from a
  // list somebody maintains, so a repo you work in is reviewable with no setup.
  // A worktree session points at its repository, not at its own directory.
  const reviewRepos = $derived.by(() => {
    if (!sel) return []
    const seen = new Map<string, { machineId: string; cwd: string; label: string }>()
    // Most specific claim first, which is the same precedence the sidebar's
    // grouping uses (repo is "cwd is a worktree OF that codebase", project is
    // "cwd is part of, or did its work in, that codebase"). Taking cwd first
    // listed a session opened in ~/coding as a repository called "coding" and
    // spent a GitHub round trip on it every load, the same way a heading called
    // "coding" was wrong for the same reason.
    const add = (machineId: string, repo?: string, cwd?: string, project?: string) => {
      const dir = (repo || project || cwd || '').replace(/\/+$/, '')
      if (!dir || machineId !== sel.id || seen.has(dir)) return
      // A review's own throwaway checkout is not a repository. The server tags
      // those sessions with the repo they are reviewing, but a record it cannot
      // resolve would otherwise put the worktree directory here and list the same
      // pull requests twice, once under a heading named after the PR number.
      if (/\/worktrees\/[^/]+\/review\/[^/]+$/.test(dir)) return
      seen.set(dir, { machineId, cwd: dir, label: dir.split('/').pop() || dir })
    }
    for (const s of app.sessions) add(s.machineId, s.repo, s.cwd, s.project)
    for (const h of app.history) add(h.machineId, h.repo, h.cwd, h.project)
    return [...seen.values()]
  })
  const selSessions = $derived(sel ? app.sessions.filter((s) => s.machineId === sel.id).length : 0)
  const selResumable = $derived(sel ? app.history.filter((h) => h.machineId === sel.id).length : 0)

  const greeting = $derived.by(() => {
    const h = new Date().getHours()
    if (h < 5) return 'Good night'
    if (h < 12) return 'Good morning'
    if (h < 17) return 'Good afternoon'
    return 'Good evening'
  })

  // Memory in binary GiB, the convention for RAM (a "16 GB" stick is 16 GiB).
  function gb(n: number): string {
    if (!n) return '—'
    const g = n / 1024 ** 3
    return g >= 100 ? `${Math.round(g)} GB` : `${g.toFixed(1)} GB`
  }
  // Disk in decimal GB (÷10^9), which is what macOS and disk makers show, so the
  // total matches the OS instead of reading ~7% smaller as binary GiB would.
  function gbDisk(n: number): string {
    if (!n) return '—'
    const g = n / 1e9
    return g >= 100 ? `${Math.round(g)} GB` : `${g.toFixed(1)} GB`
  }
  function dur(sec: number): string {
    if (!sec) return '—'
    const d = Math.floor(sec / 86400)
    const h = Math.floor((sec % 86400) / 3600)
    const m = Math.floor((sec % 3600) / 60)
    if (d > 0) return `${d}d ${h}h`
    if (h > 0) return `${h}h ${m}m`
    return `${m}m`
  }
  const memUsedPct = $derived(
    st && st.mem_total ? Math.round(((st.mem_total - st.mem_available) / st.mem_total) * 100) : 0,
  )
  // Apple Silicon reports a pressure level, not degrees; these two levels mean
  // "backing off".
  const pressureHot = $derived(st?.thermal_pressure === 'serious' || st?.thermal_pressure === 'critical')
  const capitalize = (s: string) => (s ? s[0].toUpperCase() + s.slice(1) : s)

  // A vital is only worth reading when it is a problem, so these are the only
  // reason any of them raises its voice. Everything else stays a quiet line.
  const tempHot = $derived(!!st && (st.cpu_temp_c >= 80 || pressureHot))
  const memHigh = $derived(memUsedPct >= 90)
  const diskLow = $derived(!!st && !!st.disk_total && st.disk_free / st.disk_total < 0.1)
  // What the page is actually asked from a phone at 2am: is anything working?
  const running = $derived(
    selSessions === 0
      ? 'Nothing running'
      : `${selSessions} session${selSessions === 1 ? '' : 's'} running`,
  )

  // The selected machine's Claude quota. Depends on the primitives, not on the
  // machine object, so a stats refresh that changes nothing here doesn't refetch.
  const selId = $derived(sel?.id ?? '')
  const selUrl = $derived(sel?.url ?? '')
  const selOnline = $derived(sel?.online ?? false)
  // Quota is per account: a machine can run more than one Claude login and each
  // has its own windows, so one meter could only ever describe one of them.
  // `clis` is sent only when there is a real choice, so a single-account machine
  // keeps exactly one unlabelled meter as before. '' means the default account.
  const accounts = $derived<string[]>(st?.clis?.length ? st.clis : [''])
  let uses = $state<Record<string, Usage | null>>({})
  // Why an account has no numbers, when it has none. Without this a failed read
  // just deleted the rows, which reads as "still loading" forever.
  let usageErrs = $state<Record<string, string>>({})
  // Whether this machine's quota has come back yet, either way. It gates the
  // skeleton, so the skeleton shows once per machine and never again: a refresh
  // updates the numbers in place rather than blinking the rows away and back.
  let usageLoaded = $state(false)
  // Only a real machine switch clears the meters. A transient poll blip (a
  // dropped fetch that flips a machine offline for one tick) must NOT blank
  // numbers that were right a second ago: that blanking collapsed the quota
  // rows to zero height and shoved the whole sidebar list ("dancing").
  let usageFor = ''
  // Sessions on the machine being shown, split by what they need from you. A
  // session sitting at a permission gate is doing nothing until you answer, which
  // is the one state here that can quietly waste hours.
  const machineSessions = $derived(sel ? app.sessions.filter((s) => s.machineId === sel.id) : [])
  const waiting = $derived(machineSessions.find((s) => s.state === 'awaiting_permission') ?? null)
  const liveSessions = $derived(machineSessions.filter((s) => s.state === 'running'))

  // The best account to work on right now: the most REMAINING headroom on its
  // binding window (the one that walls you first) -- the same rule server-side
  // account failover uses. An account with nothing left is not a candidate.
  const bestAccount = $derived.by(() => {
    let best: { cli: string; left: number; when: string } | null = null
    for (const cli of accounts) {
      const b = binding(uses[cli] ?? null)
      if (!b) continue
      const left = Math.max(0, 100 - b.pct)
      if (left < 2) continue
      if (!best || left > best.left) best = { cli: cli || 'Claude', left, when: b.when }
    }
    return best
  })

  // The hero answers whichever question is live, in priority order.
  const hero = $derived.by(() => {
    if (waiting) return { head: 'Needs you', sub: '' }
    if (liveSessions.length) {
      const n = liveSessions.length
      return { head: n === 1 ? '1 session working' : n + ' sessions working', sub: 'Nothing needs you right now.' }
    }
    if (!usageLoaded) return { head: greeting + '.', sub: 'Checking what your accounts have left\u2026' }
    if (bestAccount) {
      return {
        head: 'Ready to work',
        sub: bestAccount.cli + ' has ' + Math.round(bestAccount.left) + '% left' + (bestAccount.when ? ' \u00b7 ' + bestAccount.when : ''),
      }
    }
    return { head: 'Every account is spent', sub: 'Work resumes when a window resets, or schedule a run for then.' }
  })

  $effect(() => {
    const url = selUrl,
      online = selOnline,
      id = selId,
      names = accounts
    if (id !== usageFor) {
      usageFor = id
      uses = {}
      usageErrs = {}
      usageLoaded = false
    }
    if (!online) {
      usageLoaded = true // an offline machine has no quota to wait for; keep the last-good numbers
      return
    }
    let done = false
    // Each account is asked separately, and one being logged out must not blank
    // the others: settle them independently rather than failing the batch.
    const load = () =>
      Promise.all(
        names.map((cli) =>
          // Through the cache: Home is mounted twice (the dashboard and the
          // sidebar's compact copy), so this fired every usage request twice,
          // 1-8ms apart, measured. Each one shells the claude CLI for about two
          // seconds and the server holds a mutex across it, so the duplicate did
          // not double the work, it blocked a handler waiting for it. Sharing the
          // key means the two mounts share the request and the answer.
          fetchQuery(keys.usage(url, cli), () => usage(url, cli), { ttl: USAGE_TTL })
            .then((u) => {
              if (done) return
              // Keep the last good numbers if a later poll comes back empty: a
              // blip should not blank a meter that was right a minute ago.
              if (u?.session || u?.weekly) {
                uses[cli] = u
                usageErrs[cli] = ''
              } else {
                usageErrs[cli] = u?.unavailable || 'unavailable'
              }
            })
            .catch((e) => {
              if (done) return
              usageErrs[cli] = String(e?.message || e)
            }),
        ),
      ).then(() => {
        if (!done) usageLoaded = true
      })
    load()
    // The server caches for a minute; match it rather than poll faster than the
    // number can move.
    const t = setInterval(load, 60_000)
    return () => {
      done = true
      clearInterval(t)
    }
  })
  // The rolling window only carries a reset time once it has usage in it. An idle
  // 5-hour window (0% used) reports no reset, which is not "unknown" — nothing has
  // started the clock — so say that plainly instead of raising a false alarm.
  function resetsIn(w: UsageWindow | null): string {
    if (!w) return ''
    if (!w.resets_at) return w.percent > 0 ? 'reset time unknown' : 'no usage this window'
    const s = w.resets_at - Math.floor(Date.now() / 1000)
    return s <= 0 ? 'resetting' : `resets in ${dur(s)}`
  }

  // With several accounts, two meters each is a wall: six bars that mostly say
  // "fine". The limit that stops you first is the only honest single reading, so
  // an account collapses to one row showing its fuller window, named, with when
  // it frees up. Same argument the loop meter makes for its two caps. Tapping a
  // row opens both windows, so nothing is lost, it is just not all shouted at
  // once.
  type Binding = { pct: number; window: string; when: string }
  function binding(u: Usage | null): Binding | null {
    const s = u?.session ?? null
    const w = u?.weekly ?? null
    if (!s && !w) return null
    const pick = !s ? w! : !w ? s! : w.percent >= s.percent ? w : s
    return { pct: pick.percent, window: pick === w ? 'weekly' : 'session', when: shortReset(pick) }
  }
  // Terse enough for a phone: "2h 39m", not "resets in 2h 39m".
  function shortReset(w: UsageWindow): string {
    if (!w.resets_at) return w.percent > 0 ? '' : 'idle'
    const s = w.resets_at - Math.floor(Date.now() / 1000)
    return s <= 0 ? 'resetting' : dur(s)
  }
  // Which account's detail is open. One at a time: this is a glance, not a table.
  // null rather than '' for "none", because the default account's own key IS the
  // empty string, so an empty sentinel meant that account could never open.
  let openAcct = $state<string | null>(null)

  // Every window an account reports, in the order they bind: the short one first,
  // because it is the one that stops you today. Named here rather than in the
  // wire type, since what "session" and "weekly" mean is a presentation question:
  // a provider's plan may have one long window and no short one at all.
  function windowsOf(u: Usage | null): { name: string; w: UsageWindow }[] {
    const out: { name: string; w: UsageWindow }[] = []
    if (u?.session) out.push({ name: 'session', w: u.session })
    if (u?.weekly) out.push({ name: 'weekly', w: u.weekly })
    return out
  }

  // The reset as a sentence, for the expanded rows where there is room for one.
  function fullReset(w: UsageWindow): string {
    if (!w.resets_at) return w.percent > 0 ? 'reset time unknown' : 'unused'
    const s = w.resets_at - Math.floor(Date.now() / 1000)
    if (s <= 0) return 'resetting now'
    return `back in ${dur(s)}`
  }

  // Quick-start dirs for the selected machine only — so chips don't each repeat
  // the machine name (that's stated once in the section header).
  const selProjects = $derived.by(() => {
    if (!sel) return []
    const seen = new Set<string>()
    const out: { cwd: string; name: string }[] = []
    const add = (cwd: string) => {
      if (seen.has(cwd) || out.length >= 8) return
      seen.add(cwd)
      out.push({ cwd, name: cwd.replace(/\/+$/, '').split('/').slice(-1)[0] || cwd })
    }
    // Folders with a session already open are listed rather than hidden. They
    // used to be filtered out to avoid offering what was already on screen, but
    // a second agent on a repository you are already working in is the case
    // worktrees exist for, and it was unreachable from here: the folder
    // disappeared from the launcher exactly when you had it open.
    for (const s of app.sessions) if (s.machineId === sel.id) add(s.cwd)
    // A folder that is gone was a probe (a test's temp dir): nothing to start in.
    for (const h of app.history) if (h.machineId === sel.id && !h.cwd_gone) add(h.cwd)
    return out
  })

  // The launcher. Starting work is the reason this screen exists, so the screen is
  // mostly an input: type the task, pick where it runs, go. The old flow (choose a
  // folder, land in a session, then type) was three steps for one thought.
  let brief = $state('')
  let dir = $state('')
  let dirQuery = $state('')
  // Matching on the whole path, not just the leaf: two checkouts can share a name
  // ("work"), and the thing that tells them apart is the path.
  const dirMatches = $derived.by(() => {
    const q = dirQuery.trim().toLowerCase()
    if (!q) return selProjects
    return selProjects.filter((pr) => (pr.name + ' ' + pr.cwd).toLowerCase().includes(q))
  })
  let launching = $state(false)
  // Where the work runs: whatever you last picked, else the most recent project.
  const targetDir = $derived(dir || selProjects[0]?.cwd || '')
  const targetName = $derived(targetDir.replace(/\/+$/, '').split('/').slice(-1)[0] || targetDir)

  // Whether this work gets a checkout of its own. Off by default, and reset when
  // the folder changes: a base branch and a name chosen for one repository mean
  // nothing in the next.
  let wt = $state<WorktreeChoice>(noWorktree())
  let lastDir = ''
  $effect(() => {
    if (targetDir !== lastDir) {
      lastDir = targetDir
      wt = noWorktree()
    }
  })
  // The folder's current branch, so the launcher bar states it the way it states
  // the folder and the account. It used to be reachable only by opening the
  // worktree picker, which meant the one fact you check before starting work was
  // the one thing the bar did not say.
  let onBranch = $state('')
  // Whether the folder is a git repository: the third part of the destination
  // line (this checkout or a worktree) is offered only where it means something.
  let isRepoDir = $state(false)
  let branchFor = ''
  $effect(() => {
    const dir = targetDir
    if (!dir || branchFor === dir) return
    branchFor = dir
    // Cached and keyed, for two reasons. Home is mounted twice, so this fired the
    // same branch request twice 1ms apart, measured; and the worktree dialog asks
    // the identical question the moment you open it, so the answer is already here.
    // Seeded from the cache first, so the pill names the branch on the first paint
    // instead of appearing blank and filling in.
    const wtBase = app.baseForMachine(sel?.id ?? '')
    const known = peek<BranchList>(keys.branches(wtBase, dir))?.data
    onBranch = known ? (known.refs.find((r) => r.current)?.name ?? known.default) : ''
    isRepoDir = !!known
    fetchQuery(keys.branches(wtBase, dir), () => worktreeBranches(wtBase, dir), { ttl: SLOW_TTL })
      .then((b) => {
        if (branchFor !== dir) return
        onBranch = b.refs.find((r) => r.current)?.name ?? b.default
        isRepoDir = true
      })
      .catch(() => {
        if (branchFor === dir) isRepoDir = false
        // Not a repository, or a machine that cannot answer. The pill then says
        // where the work happens without naming a branch there is not.
      })
  })

  // What the pill says. Armed, it names the branch the new worktree comes off,
  // because that is the choice that was made; otherwise it names the branch the
  // work will actually run on, which is what you would check before starting.
  const wtLabel = $derived(wt.on ? `New worktree of ${wt.base || onBranch || 'the default branch'}` : 'This checkout')

  async function launch() {
    const text = brief.trim()
    if (!text || !sel || !targetDir || launching) return
    launching = true
    try {
      await app.startWork(
        sel.id,
        targetDir,
        text,
        {
          cli: acct || undefined,
          wt,
          mode: mode || undefined,
          model: onProvider ? undefined : model,
          effort: onProvider ? undefined : effort,
          providerModel: providerModelToSend(account, providerModelOf, providerModel),
        },
        files,
      )
      brief = ''
      files = []
      wt = noWorktree()
    } finally {
      launching = false
    }
  }
  // Enter sends, Shift+Enter is a newline: the same contract as the composer, so
  // the muscle memory carries over.
  function onBriefKey(e: KeyboardEvent) {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault()
      launch()
    }
  }
  // Machines are chosen from a list, not cycled through. Cycling was fine for two
  // and useless for ten: you cannot see what you are choosing between, and reaching
  // the last one takes nine taps.
  // Which account (or provider) the work runs on. Empty means the machine's default.
  // Worth choosing at the start rather than switching after: accounts differ in what
  // they have left, and a session started on a spent one stops on its first turn.
  let acct = $state('')
  const acctNames = $derived<string[]>(st?.clis ?? [])
  const acctLabel = $derived(acct || acctNames[0] || 'Claude')
  // Remaining headroom per account, so the choice is made with the number that
  // decides it rather than by remembering which one you burned this morning.
  function acctLeft(name: string): string {
    const b = binding(uses[name] ?? null)
    if (!b) return ''
    const left = Math.max(0, 100 - b.pct)
    return left < 2 ? 'spent' : Math.round(left) + '% left'
  }
  // The dot beside the chosen account is its headroom, not decoration: the whole
  // reason to pick one account over another is which of them can still finish the
  // work, and that is worth knowing before you type rather than after it stops.
  // Unknown quota stays on the gray ramp instead of guessing green.
  function acctDot(name: string): string {
    const b = binding(uses[name] ?? null)
    if (!b) return 'var(--text-4)'
    const left = Math.max(0, 100 - b.pct)
    if (left < 2) return 'var(--alert)'
    return left < 20 ? 'var(--busy)' : 'var(--live)'
  }

  // --- the composer's own choices: permission mode, model, effort ---------
  // All spawn-time flags, so they are chosen here, before the session exists.
  // Nothing chosen sends nothing, and the server's default (Auto) applies.
  let mode = $state<PermissionMode | ''>('')
  let model = $state(DEFAULT_MODEL)
  let effort = $state(DEFAULT_EFFORT)
  const shownMode = $derived<PermissionMode>(mode || 'auto')
  const yolo = $derived(shownMode === BYPASS)
  // A provider (Codex, Grok) serves one real model: the Claude tiers and the
  // effort would change nothing there, so it offers its own models instead.
  const providerModelOf = $derived<Record<string, string>>(st?.provider_models ?? {})
  const account = $derived(chosenCli(acct, acctNames))
  const onProvider = $derived(isProvider(account, providerModelOf))
  let served = $state<string[]>([])
  let providerModel = $state('')
  let servedFor = ''
  $effect(() => {
    const name = account
    if (!onProvider || servedFor === name) return
    servedFor = name
    providerModel = providerModelOf[name] ?? ''
    const base = app.baseForMachine(sel?.id ?? '')
    served = peek<string[]>(keys.providerModels(base, name))?.data ?? []
    fetchQuery(keys.providerModels(base, name), () => getProviderModels(base, name))
      .then((ms) => (served = ms))
      .catch(() => {})
  })
  const modelText = $derived(onProvider ? providerModel || account : modelOptionLabel(model))
  const brandMark = $derived(markFor(onProvider ? account : 'Claude'))
  // How many of the four bars an effort fills: X-High and Max both fill them
  // all, and the menu names which.
  const effortBars = $derived(effort === 'low' ? 1 : effort === 'medium' ? 2 : effort === 'high' || !effort ? 3 : 4)

  // --- files ---------------------------------------------------------------
  // Uploaded to the machine the work will run on, so they travel with the
  // first prompt; a different machine is a different upload, so changing it
  // drops them rather than sending ids the new machine never saw.
  let files = $state<Attachment[]>([])
  let uploading = $state(0)
  let fileInput = $state<HTMLInputElement | null>(null)
  let filesFor = ''
  $effect(() => {
    const id = sel?.id ?? ''
    if (id !== filesFor) {
      filesFor = id
      files = []
    }
  })
  async function onFiles(e: Event) {
    const input = e.currentTarget as HTMLInputElement
    const picked = [...(input.files ?? [])]
    input.value = ''
    const base = app.baseForMachine(sel?.id ?? '')
    for (const f of picked) {
      uploading += 1
      try {
        files = [...files, await uploadFile(base, f)]
      } catch (err) {
        app.actionError = `Could not attach ${f.name}: ${(err as Error).message}`
      } finally {
        uploading -= 1
      }
    }
  }

  // --- where: machines and folders ------------------------------------------
  function reachOf(m: { self?: boolean; online: boolean; checked?: boolean }): Reach {
    if (m.self || m.online) return 'online'
    return m.checked ? 'offline' : 'checking'
  }
  const thisWord = $derived(app.machines.find((m) => m.self)?.stats?.os === 'darwin' ? 'This Mac' : 'This machine')
  // Every machine, in the order every list of them shows: this one, those that
  // answer, those being asked, those that do not. With the folder a session is
  // working in right now, which is what a machine is busy with.
  const machineRows = $derived(
    inMachineOrder(
      app.machines.map((m) => {
        const busy = app.sessions.find((s) => s.machineId === m.id && app.liveState(s) === 'running')
        const where = busy ? (busy.repo || busy.project || busy.cwd).replace(/\/+$/, '').split('/').pop() || '' : ''
        return { m, self: !!m.self, reach: reachOf(m), working: where, laptop: looksLaptop(m.label) || (!!m.self && m.stats?.os === 'darwin') }
      }),
      (x) => x,
    ),
  )
  function looksLaptop(label: string) {
    const l = label.toLowerCase()
    return ['mac', 'book', 'laptop', 'air', 'thinkpad'].some((w) => l.includes(w))
  }
  const selRow = $derived(machineRows.find((r) => r.m.id === sel?.id))
  const reachWord = (r: Reach) => (r === 'online' ? 'Online' : r === 'checking' ? 'Checking' : 'Offline')
  // "/home/me/coding/kunai" -> "~/coding/kunai", for any machine's home.
  function compactPath(p: string): string {
    for (const root of ['/Users/', '/home/']) {
      if (p.startsWith(root)) {
        const rest = p.slice(root.length)
        const i = rest.indexOf('/')
        return i < 0 ? '~' : '~' + rest.slice(i)
      }
    }
    return p
  }
  const TINTS = ['azure', 'violet', 'sand']
  function pickMachine(id: string) {
    picked = id
    dir = ''
    pick = null
  }
  function pickFolder(cwd: string) {
    dir = cwd
    dirQuery = ''
    pick = null
    briefEl?.focus()
  }

  // --- pickers ----------------------------------------------------------------
  // Every picker opens from its own button and hangs under it (16 below the
  // destination line, or just under the sheet for the toolbar's), the machine
  // list lined up with the composer and the account with its button's right
  // edge, clamped to the composer; the lists under it fade while one is open.
  type Pick = 'machine' | 'folder' | 'worktree' | 'account' | 'mode' | 'model' | 'effort'
  let pick = $state<Pick | null>(null)
  let popAt = $state({ x: 0, y: 0, w: 0 })
  let composerEl = $state<HTMLElement | null>(null)
  let sheetEl = $state<HTMLElement | null>(null)
  let briefEl = $state<HTMLTextAreaElement | null>(null)
  const WIDTHS: Record<Pick, number> = { machine: 389, folder: 368, worktree: 296, account: 216, mode: 260, model: 216, effort: 216 }
  function openPick(which: Pick, e: MouseEvent) {
    if (pick === which) {
      pick = null
      return
    }
    const c = composerEl?.getBoundingClientRect()
    const b = (e.currentTarget as HTMLElement).getBoundingClientRect()
    if (!c) return
    const w = Math.min(WIDTHS[which], c.width)
    let x = b.left - c.left - 4
    if (which === 'machine') x = 0
    if (which === 'account' || which === 'model' || which === 'effort') x = b.right - c.left + 4 - w
    x = Math.max(0, Math.min(x, c.width - w))
    const toolbar = which === 'mode' || which === 'model' || which === 'effort'
    const y = toolbar ? (sheetEl?.offsetHeight ?? 0) + 1 : c.height + 16
    popAt = { x, y, w }
    pick = which
    if (which === 'folder') dirQuery = ''
  }

  // The mountain print, loaded only where it is drawn (not the phone's
  // compact copy) and inlined so the theme can turn its sun into a moon.
  let ridge = $state('')
  $effect(() => {
    if (compact || ridge) return
    import('../assets/ridge.svg?raw').then((m) => (ridge = m.default))
  })

  // Aimed from elsewhere (the sidebar's New session, a machine's +): point
  // there and be ready to type. Both copies of this screen hear it; only the
  // one on screen takes the focus.
  let aimedN = 0
  $effect(() => {
    const t = app.launchTarget
    if (!t || t.n === aimedN) return
    aimedN = t.n
    if (t.machineId) picked = t.machineId
    if (t.cwd) dir = t.cwd
    pick = null
    const phone = typeof matchMedia === 'function' && matchMedia('(max-width: 860px)').matches
    if (phone === compact) queueMicrotask(() => briefEl?.focus())
  })
</script>

<!-- An ambient wash behind the home screen, dark only: two very low-contrast
     radial pools that drift on a slow cycle. Fixed and pointer-transparent, so
     it never intercepts a tap. -->
<div class="ambient" aria-hidden="true"></div>

{#snippet chev(open: boolean)}
  <span class="chev"><Glyph name={open ? 'up-c' : 'down-c'} size={14} /></span>
{/snippet}

{#snippet reachDot(r: Reach, halo: boolean)}
  <span class="rdot {r}" class:halo aria-hidden="true"></span>
{/snippet}

<!-- The New session screen, as the desktop draws it: the question beside a
     small mountain print that turns to night with the theme; the composer,
     whose white sheet takes the task and whose shelf under it says where it
     will run and on which account; then the machine's recent folders and the
     fleet side by side, either of which is a place to start. What the machine
     is doing (its quota, its vitals, its pull requests, its schedules) follows
     underneath, where it is reference rather than the first thing you see. -->
<div class="home" class:compact>
  <!-- An unreachable machine is worth interrupting for, so it sits above
       everything rather than in the quiet reference block. -->
  {#if !st && sel}
    <div class="offbanner">
      <span class="odot"></span>
      {sel.label} is offline — no stats to show.
    </div>
  {/if}

  <!-- A resume held back because the conversation is open in a terminal: the
       choice sits on the composer, which is where the next thing happens.
       Only on the dashboard copy, never the sidebar's compact one. -->
  {#if app.resumeChoice && !compact && !app.chat}
    <ElsewhereChoice mode="resume" />
  {/if}

  <!-- Status is a sentence, not a panel: it answers "can I work" in one line. A
       session stuck on a permission gate takes the line over, because an agent
       waiting on a click you never saw is the worst state this product has. -->
  {#snippet pulseLine()}
    <p class="pulse" class:needs={!!waiting} class:working={!waiting && liveSessions.length > 0}>
      <span class="pdot2" aria-hidden="true"></span>
      {#if waiting}
        <button class="plink" onclick={() => app.open(waiting.machineId, waiting.id)}>
          {waiting.title || waiting.cwd.split('/').slice(-1)[0]} is waiting on you →
        </button>
      {:else}
        <span>{hero.head}{hero.sub ? ` · ${hero.sub}` : ''}</span>
      {/if}
    </p>
  {/snippet}

  <div class="stage">
  {#if !compact}
    <div class="intro">
      {@render pulseLine()}
      {#if ridge}<div class="ridge-art" aria-hidden="true">{@html ridge}</div>{/if}
      <h1 class="ask">What should kunai work on?</h1>
    </div>
  {:else}
    {@render pulseLine()}
  {/if}

  <div class="composer" class:yolo class:busy={launching} bind:this={composerEl}>
    <div class="sheet" bind:this={sheetEl}>
      {#if files.length || uploading}
        <div class="files">
          {#each files as f (f.id)}
            <span class="file">
              <span class="fname mono">{f.name}</span>
              {#if f.note}<span class="fnote">{f.note}</span>{/if}
              <button class="fx" onclick={() => (files = files.filter((x) => x.id !== f.id))} aria-label="Remove {f.name}">
                <Glyph name="close" size={12} />
              </button>
            </span>
          {/each}
          {#if uploading}<span class="file up">Attaching…</span>{/if}
        </div>
      {/if}
      <textarea
        class="draft"
        bind:this={briefEl}
        bind:value={brief}
        onkeydown={onBriefKey}
        rows={compact ? 2 : 3}
        placeholder={compact ? 'What should Claude work on?' : 'Describe a task…'}
        aria-label="Describe the task to start"
        title="Enter to start, Shift Enter for a new line"
      ></textarea>
      <div class="tbar">
        <button class="sq attach" onclick={() => fileInput?.click()} aria-label="Attach files" title="Attach files">
          <Glyph name="plus" size={21} />
        </button>
        <input type="file" multiple hidden bind:this={fileInput} onchange={onFiles} />
        <button class="ctl" class:on={pick === 'mode'} class:yoloink={yolo} onclick={(e) => openPick('mode', e)} title="Permission mode">
          <Glyph name="auto" size={18} />
          <span>{permissionLabel(shownMode)}</span>
          {@render chev(pick === 'mode')}
        </button>
        <span class="grow"></span>
        <button class="ctl model" class:on={pick === 'model'} onclick={(e) => openPick('model', e)} title={onProvider ? 'Model served by this provider' : 'Model'}>
          <svg class="bm" width="18" height="18" viewBox="0 0 24 24" style="color:{brandMark.color}" aria-hidden="true"><path fill="currentColor" d={brandMark.d} /></svg>
          <span class="mtext" class:mono={onProvider}>{modelText}</span>
          {@render chev(pick === 'model')}
        </button>
        {#if !onProvider}
          <button class="ctl effort" class:on={pick === 'effort'} onclick={(e) => openPick('effort', e)} title="Effort · {effortLabel(effort)}" aria-label="Effort, {effortLabel(effort)}">
            <span class="bars" aria-hidden="true">
              {#each [0, 1, 2, 3] as i (i)}<i class:dim={i >= effortBars}></i>{/each}
            </span>
          </button>
        {/if}
        <button
          class="send"
          disabled={!brief.trim() || !targetDir || launching || uploading > 0}
          onclick={launch}
          aria-label={launching ? 'Starting…' : 'Start'}
          title={launching ? 'Starting…' : 'Start (Enter). Shift Enter for a new line'}
        >
          {#if launching}<span class="sspin"></span>{:else}<Glyph name="up-send" size={22} />{/if}
        </button>
      </div>
    </div>

    <!-- Where it runs, read left to right as a path, and who runs it at the
         far end. -->
    <div class="dest">
      <button class="dbtn" class:on={pick === 'machine'} onclick={(e) => openPick('machine', e)} title={sel?.url}>
        <span class="device">
          <Glyph name={selRow?.laptop ? 'laptop' : 'server'} size={18} />
          {@render reachDot(selRow?.reach ?? 'online', true)}
        </span>
        <span class="dval">{sel?.self ? thisWord : (sel?.label ?? thisWord)}</span>
        {@render chev(pick === 'machine')}
      </button>
      <span class="slash" aria-hidden="true">/</span>
      <button class="dbtn folder" class:on={pick === 'folder'} onclick={(e) => openPick('folder', e)} title={targetDir ? `Folder · ${compactPath(targetDir)}` : 'Choose a folder'}>
        <span class="ink"><Glyph name="folder" size={18} /></span>
        <span class="dval strong">{targetName || 'Choose a folder'}</span>
        {@render chev(pick === 'folder')}
      </button>
      {#if isRepoDir}
        <span class="dgroup">
        <span class="slash" aria-hidden="true">/</span>
        <button
          class="dbtn wt"
          class:on={pick === 'worktree'}
          class:armed={wt.on}
          onclick={(e) => openPick('worktree', e)}
          title={wt.on ? 'A checkout of its own' : `Runs on ${onBranch || 'this branch'}, in this checkout`}
        >
          <Glyph name="git" size={18} />
          <span class="dval">{wtLabel}</span>
          {@render chev(pick === 'worktree')}
        </button>
        </span>
      {/if}
      <span class="grow"></span>
      <button class="dbtn acct" class:on={pick === 'account'} onclick={(e) => openPick('account', e)} title="Account or provider">
        <span class="device">
          <Glyph name="account" size={18} />
          <!-- Its headroom, not decoration: which account can still finish the
               work is worth knowing before you type rather than after it stops.
               Unknown stays grey rather than guessing green. -->
          <span class="adot" style:background={acctDot(acctLabel)} aria-hidden="true"></span>
        </span>
        <span class="dval">{acctLabel}</span>
        {@render chev(pick === 'account')}
      </button>
    </div>

    {#if pick}
      <button class="scrim" onclick={() => (pick = null)} aria-label="Close"></button>
      <div class="pop" style="left:{popAt.x}px;top:{popAt.y}px;width:{popAt.w}px" role="menu">
        {#if pick === 'machine'}
          <div class="phead">Machine</div>
          {#each machineRows as r (r.m.id)}
            {@const off = !r.self && r.reach !== 'online'}
            <button class="prow two" class:checked={r.m.id === sel?.id} disabled={off} onclick={() => pickMachine(r.m.id)} title={r.m.url}>
              <span class="tile grey t30" class:faded={off}><Glyph name={r.laptop ? 'laptop' : 'server'} size={17} /></span>
              <span class="pl">
                <span class="pn">{r.m.label}</span>
                {#if r.self}<span class="pd">{thisWord}</span>
                {:else if r.working}<span class="pd work"><Glyph name="ring-ns" size={12} />Working in {r.working}</span>{/if}
              </span>
              <span class="pstat">{@render reachDot(r.reach, false)}{reachWord(r.reach)}</span>
              <span class="pchk">{#if r.m.id === sel?.id}<Glyph name="check-2" size={16} />{/if}</span>
            </button>
          {/each}
          {#if app.machines.length <= 1}
            <p class="pnote">Other machines on your tailnet that run kunai appear here.</p>
          {/if}
        {:else if pick === 'folder'}
          <div class="phead">Recent folders on {sel?.self ? thisWord.replace('This', 'this') : sel?.label}</div>
          <!-- Typing beats scrolling once there are more folders than fit, and
               the filter matches the path as well as the name because two
               checkouts can share a leaf ("work"). -->
          {#if selProjects.length > 5}
            <input class="pq" bind:value={dirQuery} placeholder="Filter folders" aria-label="Filter folders" autocomplete="off" />
          {/if}
          <div class="plist">
            {#each dirMatches as pr, i (pr.cwd)}
              <button class="prow two" class:checked={pr.cwd === targetDir} onclick={() => pickFolder(pr.cwd)}>
                <span class="tile {TINTS[i % 3]} t30"><Glyph name="folder" size={17} /></span>
                <span class="pl"><span class="pn">{pr.name}</span><span class="pd mono">{compactPath(pr.cwd)}</span></span>
                <span class="pchk">{#if pr.cwd === targetDir}<Glyph name="check-2" size={16} />{/if}</span>
              </button>
            {/each}
            {#if selProjects.length === 0}
              <p class="pnote">No folders yet</p>
            {:else if dirMatches.length === 0}
              <p class="pnote">Nothing matches “{dirQuery}”. Browse for it below.</p>
            {/if}
          </div>
          <div class="psep"></div>
          <!-- Pinned, never scrolled away: the escape hatch for every folder the
               list does not know about. -->
          <button class="prow" onclick={() => { pick = null; dirQuery = ''; app.newSession() }}>
            <span class="soft"><Glyph name="browse" size={18} /></span>
            <span class="pl"><span class="pn">Browse folders…</span></span>
          </button>
        {:else if pick === 'worktree'}
          <div class="phead">Where it runs</div>
          <div class="wtbody">
            <WorktreeChoicePicker base={app.baseForMachine(sel?.id ?? '')} repo={targetDir} bind:value={wt} ondone={() => (pick = null)} />
          </div>
        {:else if pick === 'account'}
          <div class="phead">Account</div>
          {#each acctNames.length ? acctNames : [acctLabel] as name (name)}
            <button class="prow" class:checked={name === acctLabel} onclick={() => { acct = name; pick = null }}>
              <span class="pl"><span class="pn">{name}</span></span>
              <span class="pstat">{acctLeft(name) || 'no quota reported'}</span>
              <span class="pchk">{#if name === acctLabel}<Glyph name="check-2" size={16} />{/if}</span>
            </button>
          {/each}
        {:else if pick === 'mode'}
          <div class="phead">Permissions</div>
          {#each PERMISSION_MODES as m (m.id)}
            <div class="prow-wrap">
              <button class="prow two" class:checked={shownMode === m.id} class:grave={m.grave} onclick={() => { mode = m.id; pick = null }}>
                <span class="pl"><span class="pn">{m.label}</span><span class="pd">{m.hint}</span></span>
                <span class="pchk">{#if shownMode === m.id}<Glyph name="check-2" size={16} />{/if}</span>
              </button>
              {#if m.more}
                <Hint title={m.label} body={m.more}>
                  <button class="pinfo" aria-label="About {m.label}"><Glyph name="info" size={15} /></button>
                </Hint>
              {/if}
            </div>
          {/each}
        {:else if pick === 'model'}
          <div class="phead">Model</div>
          {#if onProvider}
            {#each providerModelChoices(providerModel, served) as m (m)}
              <button class="prow" class:checked={m === providerModel} onclick={() => { providerModel = m; pick = null }}>
                <span class="pl"><span class="pn mono">{m}</span></span>
                <span class="pchk">{#if m === providerModel}<Glyph name="check-2" size={16} />{/if}</span>
              </button>
            {:else}
              <p class="pnote">Loading models…</p>
            {/each}
          {:else}
            {#each MODELS as m (m.id)}
              <button class="prow" class:checked={m.id === model} onclick={() => { model = m.id; pick = null }}>
                <span class="pl"><span class="pn">{modelOptionLabel(m.id)}</span></span>
                {#if m.hint}<span class="pstat">{m.hint}</span>{/if}
                <span class="pchk">{#if m.id === model}<Glyph name="check-2" size={16} />{/if}</span>
              </button>
            {/each}
          {/if}
        {:else if pick === 'effort'}
          <div class="phead">Effort</div>
          {#each EFFORTS as e (e.id)}
            <button class="prow" class:checked={e.id === effort} onclick={() => { effort = e.id; pick = null }}>
              <span class="pl"><span class="pn">{e.label}</span></span>
              {#if e.hint}<span class="pstat">{e.hint}</span>{/if}
              <span class="pchk">{#if e.id === effort}<Glyph name="check-2" size={16} />{/if}</span>
            </button>
          {/each}
        {/if}
      </div>
    {/if}
  </div>

  {#if !compact}
    <!-- The machine's recent folders and the fleet, side by side: either is a
         place to start. They fade while a picker is open, so it reads first. -->
    <div class="lists" class:faded={!!pick}>
      <section class="lcol folders">
        <div class="lhead">
          <h2>Recent folders</h2>
          <button class="lbrowse" onclick={() => app.newSession()}><Glyph name="browse" size={16} />Browse…</button>
        </div>
        {#if selProjects.length === 0}
          <p class="lnote">Folders you work in show here. Browse to start in any folder.</p>
        {/if}
        {#each selProjects.slice(0, 5) as pr, i (pr.cwd)}
          <button class="lrow" onclick={() => pickFolder(pr.cwd)} title={pr.cwd}>
            <span class="tile {TINTS[i % 3]} t34"><Glyph name="folder" size={19} /></span>
            <span class="ll"><span class="ln">{pr.name}</span><span class="ld mono">{compactPath(pr.cwd)}</span></span>
            <span class="lgo"><Glyph name="right" size={16} /></span>
          </button>
        {/each}
      </section>
      <section class="lcol machines">
        <div class="lhead"><h2>Machines</h2></div>
        {#each machineRows.slice(0, 5) as r (r.m.id)}
          {@const off = !r.self && r.reach !== 'online'}
          <button class="lrow" class:off disabled={off} onclick={() => pickMachine(r.m.id)} title={r.m.url}>
            <span class="tile grey t34" class:faded={off}><Glyph name={r.laptop ? 'laptop' : 'server'} size={19} /></span>
            <span class="ll">
              <span class="ln">{r.m.label}</span>
              {#if r.self}<span class="ld">{thisWord}</span>
              {:else if r.working}<span class="ld work"><Glyph name="ring-ns" size={12} />Working in {r.working}</span>{/if}
            </span>
            <span class="lstat">{@render reachDot(r.reach, false)}{reachWord(r.reach)}</span>
          </button>
        {/each}
      </section>
    </div>
  {/if}

  </div>

  <!-- Reference below: dense and quiet, one line each. These answer questions
       you ask occasionally, so they take the space that deserves. -->
  <div class="ref" class:faded={!!pick && !compact}>
    {#if st}
      {#if st.thermal_trip}
        <p class="alarm">Ran too hot — the guard stopped every session here.</p>
      {/if}
      <div class="caps">
        {#each accounts as cli (cli)}
          {@const b = binding(uses[cli] ?? null)}
          {@const err = usageErrs[cli] ?? ''}
          {@const left = b ? Math.max(0, 100 - b.pct) : null}
          {@const spent = left !== null && left < 2}
          {@const rows = windowsOf(uses[cli] ?? null)}
          <!-- Collapsed, an account is one line about the limit that stops you
               first, because several accounts times two windows is a wall of bars
               that mostly say "fine". Both windows are a tap away rather than
               hidden: the reset that matters is often the other one. -->
          <button
            class="cap"
            class:spent
            class:on={openAcct === cli}
            disabled={rows.length === 0}
            aria-expanded={openAcct === cli}
            onclick={() => (openAcct = openAcct === cli ? null : cli)}
          >
            <span class="cname">{cli || 'Claude'}</span>
            {#if left !== null}
              <span class="cbar" aria-hidden="true"><i style="width:{spent ? 0 : Math.max(4, left)}%"></i></span>
              <span class="cnum mono">{spent ? 'spent' : Math.round(left) + '%'}</span>
              <!-- When it frees up, on the line rather than in a tooltip: a phone
                   has no hover, and "39%" without a time is half an answer. -->
              {#if b?.when}<span class="cwhen mono">{b.when}</span>{/if}
            {:else}
              <span class="cnum mono">{err ? 'no quota' : '—'}</span>
            {/if}
          </button>
        {/each}
      </div>
      <!-- Why, for the accounts that could not answer: the server's own
           sentence, since "no quota" alone is indistinguishable from "this
           provider has no quota to show". Only when a reason exists. -->
      {#each Object.entries(usageErrs).filter(([, m]) => m) as [cli, msg] (cli)}
        <p class="capwhy">
          <span class="cwho">{cli || 'Claude'}</span>{msg}
        </p>
      {/each}
      {#if openAcct !== null && windowsOf(uses[openAcct] ?? null).length > 0}
        <!-- Every window this account has, named, with what is left and when it
             comes back. One account at a time: this is a glance, not a table. -->
        <dl class="capdetail mono">
          {#each windowsOf(uses[openAcct] ?? null) as row (row.name)}
            {@const wleft = Math.max(0, 100 - row.w.percent)}
            <div class:spent={wleft < 2}>
              <dt>{row.name}</dt>
              <dd class="dbar" aria-hidden="true"><i style="width:{wleft < 2 ? 0 : Math.max(4, wleft)}%"></i></dd>
              <dd class="dnum">{Math.round(wleft)}% left</dd>
              <dd class="dwhen">{fullReset(row.w)}</dd>
            </div>
          {/each}
        </dl>
      {/if}
      <p class="vline mono">
        {#if st.hostname}{st.hostname}{/if}
        {#if st.cpu_temp_c > 0}<span class:warn={tempHot}> · {Math.round(st.cpu_temp_c)}°C</span>
        {:else if st.thermal_pressure}<span class:warn={tempHot}> · {capitalize(st.thermal_pressure)}</span>{/if}
        {#if st.mem_total}<span class:warn={memHigh}> · {memUsedPct}% memory</span>{/if}
        {#if st.disk_total}<span class:warn={diskLow}> · {gbDisk(st.disk_free)} free</span>{/if}
        {#if st.uptime_sec}<span> · up {dur(st.uptime_sec)}</span>{/if}
        {#if st.claude_version}<span> · claude {st.claude_version}</span>{/if}
      </p>
    {/if}
    <!-- The pull requests on the repositories this machine has open, each one a
         click away from a review, then the runs scheduled for later. -->
    <PullRequests repos={reviewRepos} />
    <Schedules />
  </div>
</div>

<style>
  /* The ambient wash, dark only: on the cream canvas it does not show. Two
     pools, offset and drifting on different periods so the motion never reads
     as a loop you can count. */
  :global(:root:not([data-theme='dark'])) .ambient {
    display: none;
  }
  .ambient {
    position: fixed;
    inset: 0;
    z-index: 0;
    pointer-events: none;
    background:
      radial-gradient(46rem 30rem at 50% 42%, rgba(255, 255, 255, 0.035), transparent 68%),
      radial-gradient(58rem 38rem at 14% 6%, rgba(255, 255, 255, 0.02), transparent 70%);
    animation: drift 42s ease-in-out infinite alternate;
  }
  @keyframes drift {
    from {
      transform: translate3d(0, 0, 0) scale(1);
    }
    to {
      transform: translate3d(-2.5%, 1.5%, 0) scale(1.06);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .ambient {
      animation: none;
    }
  }

  /* The column: the desktop's 816, centred in the pane and lifted a little,
     as its 1440 x 900 frame places it. */
  .home {
    position: relative;
    z-index: 1;
    display: flex;
    flex-direction: column;
    color: var(--a-ink);
    letter-spacing: -0.18px;
  }
  .home:not(.compact) {
    width: 100%;
    max-width: 864px;
    margin: 0 auto;
    padding: 0 24px 56px;
  }
  /* The question, the composer and the two lists are placed as the desktop
     places its 628-high block: centred in the pane under the 48 bar and lifted
     45 (so the composer lands where its 1440 x 900 frame has it). What follows
     is reference, under the fold on a laptop screen. */
  .home:not(.compact) .stage {
    display: flex;
    flex-direction: column;
    padding-top: max(16px, calc((100dvh - 682px) / 2 - 48px));
  }
  .compact .stage {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .home.compact {
    gap: 12px;
  }
  .offbanner {
    display: flex;
    align-items: center;
    gap: 9px;
    margin-bottom: 14px;
    padding: 12px 16px;
    background: var(--a-surface);
    border: 1px solid var(--a-line);
    border-radius: 14px;
    color: var(--a-muted);
    font-size: 13px;
  }
  .odot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--alert);
  }

  /* --- the question, beside the print ------------------------------------- */
  .intro {
    position: relative;
    flex: none;
    height: 150px;
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    padding: 0 0 25px 2px;
  }
  .ridge-art {
    position: absolute;
    right: 2px;
    bottom: 0;
    width: 344px;
    height: calc(344px * 150 / 390);
    pointer-events: none;
  }
  .ask {
    position: relative;
    margin: 0;
    font-optical-sizing: none;
    font-family: var(--serif);
    font-weight: 400;
    font-size: 39px;
    line-height: 46px;
    letter-spacing: -1.15px;
    color: var(--a-ink);
  }
  :global(:root[data-theme='dark']) .ask {
    font-family: var(--sans);
    font-weight: 500;
    font-size: 34px;
    line-height: 44px;
    letter-spacing: -1.35px;
  }
  @media (max-width: 1080px) {
    .ridge-art {
      opacity: 0.35;
    }
  }

  /* The status line: quiet, at the top of the question's block. */
  .pulse {
    margin: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    line-height: 18px;
    color: var(--a-muted);
  }
  .intro .pulse {
    position: absolute;
    top: 0;
    left: 2px;
    right: 360px;
  }
  .pdot2 {
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--a-ring);
  }
  .pulse.working .pdot2 {
    background: var(--a-blue);
  }
  .pulse.needs .pdot2 {
    background: var(--a-peach);
    animation: hpulse 1.6s ease-in-out infinite;
  }
  @keyframes hpulse {
    50% {
      opacity: 0.35;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .pulse.needs .pdot2 {
      animation: none;
    }
  }
  .plink {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
    font-weight: 500;
    color: var(--a-peach);
    text-align: left;
  }
  .plink:hover {
    text-decoration: underline;
  }

  /* --- the composer ----------------------------------------------------------
     An outer edge on the shelf colour, the white sheet set inside it, and the
     destination line on the shelf under the sheet. */
  .composer {
    position: relative;
    flex: none;
    border: 1px solid var(--a-edge);
    border-radius: 22px;
    background: var(--a-shelf);
    box-shadow: var(--a-composer-shadow);
  }
  .composer.yolo {
    border-color: var(--yolo-ink);
  }
  .composer.busy {
    opacity: 0.8;
  }
  .sheet {
    background: var(--a-surface);
    border-radius: 21px 21px 16px 16px;
    border-bottom: 1px solid var(--a-line);
  }
  .draft {
    display: block;
    width: 100%;
    min-height: 107px;
    padding: 20px 22px 8px;
    border: none;
    outline: none;
    resize: none;
    background: none;
    font-family: var(--sans);
    font-size: 17px;
    line-height: 25px;
    letter-spacing: -0.18px;
    color: var(--a-ink);
    caret-color: var(--a-clay);
  }
  .composer.yolo .draft {
    color: var(--yolo-ink);
    caret-color: var(--yolo-ink);
  }
  .draft::placeholder {
    color: var(--a-placeholder);
  }
  .files {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding: 14px 18px 0;
  }
  .file {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
    height: 28px;
    padding: 0 4px 0 10px;
    border-radius: 8px;
    background: var(--a-control);
    font-size: 12.5px;
    color: var(--a-soft);
  }
  .file.up {
    padding-right: 10px;
    color: var(--a-muted);
  }
  .fname {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .fnote {
    color: var(--a-muted);
  }
  .fx {
    width: 20px;
    height: 20px;
    border-radius: 6px;
    display: grid;
    place-items: center;
    color: var(--a-muted);
  }
  .fx:hover {
    background: var(--a-hover);
    color: var(--a-ink);
  }

  /* The toolbar: + and the permission mode on the left, the model, its effort
     and Send on the right. 34-high controls, 9 across, radius 7. */
  .tbar {
    display: flex;
    align-items: center;
    gap: 4px;
    height: 49px;
    padding: 0 13px 13px;
    font-size: 13.5px;
    color: var(--a-soft);
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .sq.attach {
    flex: none;
    width: 36px;
    height: 36px;
    border-radius: 11px;
    display: grid;
    place-items: center;
    color: var(--a-soft);
  }
  .ctl {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    height: 34px;
    padding: 0 9px;
    border-radius: 7px;
    font-size: 13.5px;
    font-weight: 500;
    color: var(--a-soft);
    min-width: 0;
  }
  .sq.attach:hover,
  .ctl:hover,
  .ctl.on {
    background: var(--a-hover);
  }
  .ctl.yoloink {
    color: var(--yolo-ink);
  }
  .ctl.model {
    font-size: 14px;
    color: var(--a-ink);
  }
  .mtext {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .mtext.mono {
    font-size: 12.5px;
  }
  .bm {
    flex: none;
  }
  .chev {
    flex: none;
    display: flex;
    color: var(--a-muted);
  }
  /* Effort as four ascending bars, as many filled as the effort is high. */
  .ctl.effort {
    padding: 0 6px;
    margin-left: -5px;
  }
  .bars {
    position: relative;
    width: 16px;
    height: 16px;
  }
  .bars i {
    position: absolute;
    width: 2.5px;
    bottom: 1.75px;
    border-radius: 1.25px;
    background: var(--a-soft);
  }
  .bars i:nth-child(1) {
    left: 0.75px;
    top: 9.75px;
  }
  .bars i:nth-child(2) {
    left: 4.75px;
    top: 6.75px;
  }
  .bars i:nth-child(3) {
    left: 8.75px;
    top: 3.75px;
  }
  .bars i:nth-child(4) {
    left: 12.75px;
    top: 0.75px;
  }
  .bars i.dim {
    opacity: 0.3;
  }
  .send {
    flex: none;
    width: 36px;
    height: 36px;
    margin-left: 4px;
    border-radius: 11px;
    display: grid;
    place-items: center;
    background: var(--a-clay);
    color: #ffffff;
  }
  .send:disabled {
    cursor: default;
  }
  .send:not(:disabled):hover {
    filter: brightness(1.06);
  }
  .sspin {
    width: 14px;
    height: 14px;
    border-radius: 50%;
    border: 2px solid rgba(255, 255, 255, 0.35);
    border-top-color: #ffffff;
    animation: sspin 0.8s linear infinite;
  }
  @keyframes sspin {
    to {
      transform: rotate(360deg);
    }
  }

  /* The destination line: machine / folder / checkout, and the account. */
  .dest {
    display: flex;
    align-items: center;
    gap: 3px;
    height: 51px;
    padding: 0 12px;
    font-size: 13.5px;
    line-height: 17px;
    font-weight: 500;
    color: var(--a-soft);
  }
  .dbtn {
    position: relative;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    height: 34px;
    padding: 0 9px;
    border-radius: 7px;
    color: var(--a-soft);
  }
  .dbtn:hover,
  .dbtn.on {
    background: var(--a-hover);
  }
  .dbtn.folder {
    max-width: 322px;
  }
  /* The checkout and the slash before it wrap together on a narrow screen. */
  .dgroup {
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 3px;
  }
  .dbtn.wt {
    max-width: 260px;
  }
  .dbtn.wt.armed {
    color: var(--a-blue);
  }
  .dval {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dval.strong {
    color: var(--a-ink);
    font-weight: 600;
  }
  .ink {
    display: flex;
    color: var(--a-ink);
  }
  .slash {
    flex: none;
    padding: 0 2px;
    font-size: 15px;
    font-weight: 400;
    color: var(--a-muted);
    opacity: 0.58;
  }
  .device {
    position: relative;
    flex: none;
    width: 18px;
    height: 18px;
  }
  .device .rdot.halo {
    position: absolute;
    right: -2.5px;
    bottom: -0.5px;
  }
  .adot {
    position: absolute;
    right: -2px;
    bottom: -1px;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    border: 1.5px solid var(--a-shelf);
  }

  /* A reach mark: green answering, grey being asked, a hollow ring offline. */
  .rdot {
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--a-online);
  }
  .rdot.checking {
    background: var(--a-ring);
  }
  .rdot.offline {
    background: none;
    box-shadow: inset 0 0 0 1.4px var(--a-ring);
  }
  .rdot.halo {
    width: 10px;
    height: 10px;
    border: 1.5px solid var(--a-shelf);
  }
  .rdot.halo.offline {
    background: var(--a-shelf);
    box-shadow: inset 0 0 0 1.4px var(--a-ring);
  }

  /* --- pickers: the desktop's popover ---------------------------------------- */
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 30;
    cursor: default;
  }
  .pop {
    position: absolute;
    z-index: 31;
    max-height: min(420px, 60vh);
    overflow-y: auto;
    padding: 6px;
    background: var(--a-surface);
    border: 1px solid var(--a-edge);
    border-radius: 15px;
    box-shadow: var(--a-float);
    color: var(--a-ink);
    display: flex;
    flex-direction: column;
  }
  .phead {
    padding: 5px 9px;
    font-size: 12px;
    line-height: 20px;
    font-weight: 600;
    letter-spacing: 0;
    color: var(--a-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .plist {
    display: flex;
    flex-direction: column;
  }
  .prow-wrap {
    position: relative;
  }
  .prow {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 34px;
    padding: 7px 10px;
    border-radius: 7px;
    font-size: 13.5px;
    font-weight: 500;
    color: var(--a-ink);
    text-align: left;
  }
  .prow.two {
    min-height: 52px;
  }
  .prow:hover:not(:disabled),
  .prow.checked {
    background: var(--a-hover);
  }
  .prow:disabled {
    color: var(--a-muted);
    cursor: default;
  }
  .prow.grave .pn {
    color: var(--yolo-ink);
  }
  .pl {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .pn {
    line-height: 19px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pd {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    line-height: 17px;
    font-weight: 400;
    color: var(--a-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pd.mono {
    display: block;
    font-size: 11.5px;
    letter-spacing: -0.2px;
  }
  .pd.work {
    color: var(--a-blue);
  }
  .pstat {
    flex: none;
    display: flex;
    align-items: center;
    gap: 7px;
    margin-right: 4px;
    font-size: 12px;
    font-weight: 400;
    color: var(--a-muted);
  }
  .pchk {
    flex: none;
    width: 16px;
    display: flex;
  }
  .pinfo {
    position: absolute;
    right: 34px;
    top: 50%;
    transform: translateY(-50%);
    width: 24px;
    height: 24px;
    border-radius: 6px;
    display: grid;
    place-items: center;
    color: var(--a-muted);
  }
  .pinfo:hover {
    background: var(--a-hover);
  }
  .psep {
    flex: none;
    height: 1px;
    margin: 5px 4px;
    background: var(--a-pop-rule);
  }
  .pnote {
    margin: 0;
    padding: 6px 10px;
    font-size: 12.5px;
    line-height: 17px;
    color: var(--a-muted);
  }
  .pq {
    margin: 2px 4px 6px;
    padding: 7px 10px;
    border: 1px solid var(--a-line);
    border-radius: 8px;
    background: var(--a-surface);
    color: var(--a-ink);
    font-size: 13px;
    outline: none;
  }
  .pq:focus {
    border-color: var(--a-edge);
  }
  .soft {
    display: flex;
    color: var(--a-soft);
  }
  .wtbody {
    padding: 2px 4px 4px;
  }

  /* The tinted tiles a folder or machine is led by. */
  .tile {
    flex: none;
    display: grid;
    place-items: center;
  }
  .tile.t30 {
    width: 30px;
    height: 30px;
    border-radius: 8px;
  }
  .tile.t34 {
    width: 34px;
    height: 34px;
    border-radius: 10px;
  }
  .tile.azure {
    background: var(--a-azure-bg);
    color: var(--a-azure);
  }
  .tile.violet {
    background: var(--a-violet-bg);
    color: var(--a-violet);
  }
  .tile.sand {
    background: var(--a-sand-bg);
    color: var(--a-sand);
  }
  .tile.grey {
    background: var(--a-grey-bg);
    color: var(--a-grey);
  }
  .tile.faded {
    opacity: 0.64;
  }

  /* --- the two lists ------------------------------------------------------- */
  .lists {
    flex: none;
    display: flex;
    gap: 60px;
    margin: 40px 5px 0;
    transition: opacity var(--t) var(--ease);
  }
  .lists.faded,
  .ref.faded {
    opacity: 0.18;
  }
  .lcol.folders {
    flex: none;
    width: calc((100% - 60px) * 390.75 / 746);
  }
  .lcol.machines {
    flex: 1;
    min-width: 0;
  }
  .lhead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 39px;
    padding-bottom: 10px;
    margin-bottom: 6px;
    border-bottom: 1px solid var(--a-line);
  }
  .lhead h2 {
    margin: 0;
    font-size: 15px;
    line-height: 20px;
    font-weight: 600;
    letter-spacing: -0.22px;
    color: var(--a-ink);
  }
  .lbrowse {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 7px;
    margin-right: -6px;
    border-radius: 7px;
    font-size: 13px;
    font-weight: 500;
    color: var(--a-soft);
  }
  .lbrowse:hover {
    background: var(--a-hover);
  }
  .lnote {
    margin: 0;
    padding-top: 10px;
    font-size: 13px;
    color: var(--a-muted);
  }
  .lrow {
    width: calc(100% + 16px);
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 61px;
    padding: 8px;
    margin: 0 -8px;
    border-radius: 7px;
    font-size: 14.5px;
    line-height: 19px;
    font-weight: 500;
    letter-spacing: -0.1px;
    color: var(--a-ink);
    text-align: left;
  }
  .lrow:hover:not(:disabled) {
    background: var(--a-hover);
  }
  .lrow.off {
    color: var(--a-muted);
    cursor: default;
  }
  .ll {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .ln {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ld {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 13px;
    line-height: 17px;
    font-weight: 400;
    color: var(--a-muted);
    overflow: hidden;
    white-space: nowrap;
  }
  .ld.mono {
    display: block;
    font-size: 12.5px;
    letter-spacing: -0.2px;
    text-overflow: ellipsis;
  }
  .ld.work {
    color: var(--a-blue);
  }
  .lgo {
    flex: none;
    display: flex;
    color: var(--a-muted);
    visibility: hidden;
  }
  .lrow:hover .lgo {
    visibility: visible;
  }
  .lstat {
    flex: none;
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 12.5px;
    line-height: 17px;
    font-weight: 400;
    color: var(--a-muted);
  }

  /* --- reference: dense, quiet ---------------------------------------------- */
  .ref {
    display: flex;
    flex-direction: column;
    gap: 11px;
    margin-top: 34px;
    transition: opacity var(--t) var(--ease);
  }
  .compact .ref {
    margin-top: 4px;
  }
  .alarm {
    margin: 0;
    font-size: 13px;
    color: var(--alert);
  }
  /* Capacity as inline chips, each bar showing what is LEFT, so a longer bar is
     good news and a spent account simply says when it is back. */
  .caps {
    display: flex;
    flex-wrap: wrap;
    gap: 7px 16px;
  }
  .cap {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    padding: 3px 6px;
    margin: -3px -6px;
    border-radius: 7px;
    font-size: 12.5px;
    color: var(--a-ink);
    text-align: left;
  }
  .cap:hover:not(:disabled),
  .cap.on {
    background: var(--a-hover);
  }
  .cap:disabled {
    cursor: default;
  }
  .cap.spent {
    color: var(--a-muted);
  }
  .cname {
    max-width: 130px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .cbar {
    flex: none;
    width: 46px;
    height: 4px;
    border-radius: 2px;
    background: var(--track);
    overflow: hidden;
  }
  .cbar i {
    display: block;
    height: 100%;
    background: var(--a-soft);
  }
  .cnum {
    font-size: 12px;
    color: var(--a-soft);
  }
  .cap.spent .cnum {
    color: var(--a-muted);
  }
  .cwhen {
    font-size: 11px;
    color: var(--a-muted);
  }
  .capwhy {
    margin: 0 2px;
    font-size: 11.5px;
    line-height: 1.5;
    color: var(--a-muted);
  }
  .cwho {
    color: var(--a-soft);
  }
  .cwho::after {
    content: ' — ';
  }
  .capdetail {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 0;
    padding: 8px 10px;
    border-left: 1px solid var(--a-line);
    font-size: 11.5px;
  }
  .capdetail div {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .capdetail dt {
    width: 54px;
    flex: none;
    color: var(--a-muted);
  }
  .capdetail dd {
    margin: 0;
    color: var(--a-soft);
  }
  .capdetail .dbar {
    flex: none;
    width: 60px;
    height: 4px;
    border-radius: 2px;
    background: var(--track);
    overflow: hidden;
  }
  .capdetail .dbar i {
    display: block;
    height: 100%;
    background: var(--a-soft);
  }
  .capdetail .dnum {
    width: 62px;
    flex: none;
  }
  .capdetail .dwhen {
    color: var(--a-muted);
  }
  .capdetail div.spent .dnum,
  .capdetail div.spent dt {
    color: var(--a-muted);
  }
  .vline {
    margin: 0;
    font-size: 12px;
    color: var(--a-muted);
  }
  .vline .warn {
    color: var(--alert);
  }

  /* On a phone the composer is the whole width and every control a finger
     has to hit is at least 40px; the destination line wraps rather than
     squeezing the folder's name out. */
  @media (max-width: 860px) {
    .composer {
      border-radius: 20px;
    }
    .sheet {
      border-radius: 19px 19px 14px 14px;
    }
    .draft {
      min-height: 84px;
      padding: 16px 16px 6px;
      font-size: 16px;
      line-height: 23px;
    }
    .tbar {
      height: auto;
      padding: 0 8px 8px;
      gap: 2px;
    }
    .ctl,
    .sq.attach,
    .send {
      height: 40px;
    }
    .sq.attach,
    .send {
      width: 40px;
    }
    .dest {
      height: auto;
      min-height: 51px;
      flex-wrap: wrap;
      padding: 4px 6px;
      row-gap: 0;
    }
    .dbtn {
      height: 40px;
      padding: 0 7px;
    }
    .dbtn.folder {
      max-width: 200px;
    }
    /* The line wraps here, and a path's slash at the start of a line reads
       as a stray mark. */
    .slash {
      display: none;
    }
  }
</style>
