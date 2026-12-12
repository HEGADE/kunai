// The sidebar's session list as a tree: machine > folder > session, flattened
// into rows the sidebar draws top to bottom, each carrying its depth and which
// guide lines run past it. The desktop app's rules
// (desktop/src/api/sidebartree.rs), ported so the two clients fold, order and
// group the same way.
//
// Every machine is a level of its own, even when there is only one ("This
// Mac"): this machine first, then those that answer, those being asked and
// those that do not. An offline machine is one line with nothing under it.
//
// Folding has defaults, and what the person opened or closed by hand wins and
// is remembered. A folder with a session at work is always open (a session
// that needs you must never hide); one with an unread result opens; any other
// is open only if something in it happened in the last week, and with three
// sessions or fewer on one machine everything is open. A machine is open when
// it is this one or holds live or unread work. A closed ancestor shows what it
// hides as totals: waiting, working, unread.
//
// Folders sort by the most urgent thing in them (waiting, working, unread,
// history), then by how recently they were touched, then by name, Other last.
// Inside a folder whole families do the same: a delegated session sits right
// under the one that delegated it, one level further in.
//
// Pure, so the rules can be held by tests (web/tests/units.mjs).

import { groupLabel, type Groupable } from './grouping.ts'

/** Sessions a folder shows before "N more". A live or unread session always
 *  shows, even past this, with the parent its handoff needs. */
export const FOLDER_SHOWS = 3
/** A folder untouched for longer than this starts closed. */
export const RECENT_MS = 7 * 86_400_000
/** At most this many sessions on a single machine opens every folder. */
export const SMALL = 3
/** Past sessions the sidebar holds across all folders. Each folder shows only
 *  its newest few at first, so this can be generous; the rest are in All
 *  sessions. */
export const RECENT_MAX = 40
/** The folder that holds sessions with no codebase of their own. */
export const OTHER = 'Other'

export type Reach = 'online' | 'checking' | 'offline'

/** A folder's fold key: machine and folder, since two machines often hold the
 *  same codebase. */
export const folderKey = (machine: string, label: string) => `f:${machine}/${label}`
export const machineKey = (machine: string) => `m:${machine}`

/** What the person opened (true) or closed (false) by hand, by key. */
export type Overrides = Record<string, boolean>

/** A folder that holds codebases rather than being one: a home directory or a
 *  temporary one. A session started there is not grouped under it. */
export function isContainer(path: string): boolean {
  const p = path.trim().replace(/\/+$/, '')
  if (!p || p === '/root' || p === '/tmp' || p === '/private/tmp') return true
  if (p.startsWith('/tmp/') || p.startsWith('/private/tmp/') || p.startsWith('/var/folders/')) return true
  // /Users/<u> and /home/<u>, exactly: one segment under them.
  return ['/Users/', '/home/'].some((h) => {
    if (!p.startsWith(h)) return false
    const rest = p.slice(h.length)
    return rest.length > 0 && !rest.includes('/')
  })
}

/** The folder a session's new siblings start in: its most specific codebase. */
export function folderOf(s: Groupable): string {
  return [s.repo, s.project, s.cwd].find((p) => !!p?.trim()) ?? ''
}

/** Whether a session belongs in Other: nobody named its workspace, and it has
 *  no codebase (the server found no checkout and no clear child folder), or
 *  what it has is a container. */
export function isOther(s: Groupable): boolean {
  if (s.workspace?.trim()) return false
  if (!s.repo?.trim() && !s.project?.trim()) return true
  return isContainer(folderOf(s))
}

/** One session as the tree needs to know it. */
export interface TreeItem extends Groupable {
  machineId: string
  /** Its id, and the session that delegated it, for the handoff families. */
  id?: string
  parent?: string
  /** The branch its checkout is on. */
  branch?: string
  /** A live session (open in the server), rather than a past transcript. */
  live: boolean
  /** Keeps its folder open: running, waiting on you, or agents still at it. */
  working: boolean
  /** Stopped to ask you something. */
  awaiting: boolean
  /** Running a turn (or agents running after one), for its priority. Falls
   *  back to `working` when not given. */
  running?: boolean
  /** Finished and not opened since on this device. */
  unread?: boolean
  /** When it last happened (unix ms); a live session is "now". */
  touched: number
}

/** How urgent a session is: waiting on you, working, an unread result, or
 *  history. Lower sorts first. */
export function priority(it: TreeItem): number {
  if (it.awaiting) return 0
  if (it.running ?? it.working) return 1
  if (it.unread) return 2
  return 3
}

/** The totals a closed ancestor shows for what it hides. */
export interface Rollup {
  ask: number
  run: number
  unread: number
}

export const anyRollup = (r: Rollup) => r.ask + r.run + r.unread > 0

function rollupOf(items: TreeItem[]): Rollup {
  const r: Rollup = { ask: 0, run: 0, unread: 0 }
  for (const it of items) {
    const p = priority(it)
    if (p === 0) r.ask += 1
    else if (p === 1) r.run += 1
    else if (p === 2) r.unread += 1
  }
  return r
}

/** A branch a checkout sits on by default, never worth a label. */
export function defaultBranch(b?: string): boolean {
  return !b || b === 'main' || b === 'master' || b === 'trunk'
}

export interface Folder<T> {
  key: string
  label: string
  /** A workspace somebody named, rather than a folder. */
  named: boolean
  /** The Other folder, which always sits last. */
  other: boolean
  working: boolean
  live: boolean
  touched: number
  items: T[]
  /** What it holds that wants attention, for its totals when closed. */
  rollup: Rollup
  /** Its most urgent session's priority. */
  urgency: number
  /** The one non-default branch all its live work shares, said on the
   *  folder; several are said under each title instead. */
  branch?: string
  multiBranch: boolean
}

/** Groups one machine's sessions into folders, in the order given, with
 *  Other last whatever it holds. `tree` then sorts them by urgency. */
export function buildFolders<T extends TreeItem>(machine: string, items: T[]): Folder<T>[] {
  const out: Folder<T>[] = []
  for (const it of items) {
    const other = isOther(it)
    const label = other ? OTHER : groupLabel(it)
    let f = out.find((g) => g.label === label && g.other === other)
    if (!f) {
      f = {
        key: folderKey(machine, label),
        label,
        named: false,
        other,
        working: false,
        live: false,
        touched: 0,
        items: [],
        rollup: { ask: 0, run: 0, unread: 0 },
        urgency: 3,
        multiBranch: false,
      }
      out.push(f)
    }
    f.items.push(it)
    f.named ||= !!it.workspace?.trim()
    f.working ||= it.working
    f.live ||= it.live
    f.touched = Math.max(f.touched, it.touched)
  }
  for (const f of out) {
    f.rollup = rollupOf(f.items)
    f.urgency = Math.min(3, ...f.items.map(priority))
    const branches = new Set(f.items.filter((i) => i.live && !defaultBranch(i.branch)).map((i) => i.branch as string))
    f.branch = branches.size === 1 ? [...branches][0] : undefined
    f.multiBranch = branches.size > 1
  }
  return [...out.filter((f) => !f.other), ...out.filter((f) => f.other)]
}

export interface FoldOptions {
  /** "View all sessions" (or a search): every group open. */
  viewAll?: boolean
  /** Every folder on a small machine opens. */
  small?: boolean
  /** Groups left open by ending "View all" with a fold (not remembered). */
  keptOpen?: Set<string>
}

const manual = (key: string, o: Overrides, kept?: Set<string>): boolean | undefined =>
  o[key] ?? (kept?.has(key) ? true : undefined)

/** Whether a folder shows its sessions. */
export function folderOpen(f: Folder<TreeItem>, o: Overrides, now: number, opts: FoldOptions = {}): boolean {
  // A session at work, above all one waiting on you, never hides.
  if (f.working || opts.viewAll) return true
  const m = manual(f.key, o, opts.keptOpen)
  if (m !== undefined) return m
  return f.rollup.unread > 0 || !!opts.small || (f.touched > 0 && now - f.touched <= RECENT_MS)
}

/** Whether a machine shows its folders when nobody said: this one, or one
 *  with live or unread work. An offline machine never opens. */
export function machineOpen(key: string, o: Overrides, byDefault: boolean, opts: FoldOptions = {}, reach: Reach = 'online'): boolean {
  if (reach === 'offline') return false
  if (opts.viewAll) return true
  return manual(key, o, opts.keptOpen) ?? byDefault
}

/** Where a machine sorts: this machine, then the ones that answer, then the
 *  ones still being asked, then the ones that do not. An offline machine has
 *  nothing to open, so it must never sit between two that do. */
export function machineBand(self: boolean, reach: Reach): number {
  if (self) return 0
  return reach === 'online' ? 1 : reach === 'checking' ? 2 : 3
}

/** Machines in the order every list of them shows: by band, and in the order
 *  they came within a band (Array.prototype.sort is stable). */
export function inMachineOrder<M>(items: M[], facts: (m: M) => { self: boolean; reach: Reach }): M[] {
  return [...items].sort((a, b) => {
    const fa = facts(a)
    const fb = facts(b)
    return machineBand(fa.self, fa.reach) - machineBand(fb.self, fb.reach)
  })
}

export interface MachineIn<T> {
  id: string
  label: string
  self: boolean
  reach: Reach
  laptop: boolean
  items: T[]
}

export type Node<T> =
  | {
      kind: 'machine'
      key: string
      id: string
      label: string
      reach: Reach
      laptop: boolean
      self: boolean
      open: boolean
      rollup: Rollup
      empty: boolean
    }
  | { kind: 'folder'; key: string; folder: Folder<T>; open: boolean }
  | {
      kind: 'session'
      item: T
      /** The account named beside a handoff's title, only for handoffs. */
      handoff: boolean
      /** Its branch, said under the title when one folder holds several. */
      branch?: string
      /** A delegated session, under the one that delegated it. */
      child: boolean
    }
  /** "N more" under a folder's first few, or "Show fewer" once it shows all. */
  | { kind: 'more'; key: string; hidden: number; all: boolean }

export interface Row<T> {
  node: Node<T>
  /** The machine this row is on. */
  machine: string
  depth: number
  /** For each guide column 0..depth: whether its line runs on below this row. */
  rails: boolean[]
  /** Has children shown under it. */
  kids: boolean
  /** The first child of its parent (its elbow starts a little above it). */
  first: boolean
}

interface T_<T> {
  node: Node<T>
  kids: T_<T>[]
}

export interface TreeOptions {
  /** Folders opened past their first few. */
  showAll?: Set<string>
  /** "View all sessions": every group open and nothing held back. A search
   *  asks for the same thing, since it is a question about what is there. */
  expandAll?: boolean
  /** Groups left open by ending "View all" with a fold. */
  keptOpen?: Set<string>
}

/** A folder's items as families (a session and those it delegated), most
 *  urgent family first, in the order they came within a priority. */
export function families<T extends TreeItem>(items: T[]): T[][] {
  const present = new Set(items.map((i) => i.id).filter(Boolean))
  const parentOf = (it: T) => (it.parent && it.parent !== it.id && present.has(it.parent) ? it.parent : '')
  const fams: T[][] = []
  for (const r of items.filter((i) => !parentOf(i))) {
    fams.push([r, ...items.filter((c) => parentOf(c) === r.id)])
  }
  // A child whose parent is itself a child would be lost above; keep it.
  const placed = new Set(fams.flat())
  for (const it of items) if (!placed.has(it)) fams.push([it])
  const rank = (f: T[]) => Math.min(...f.map(priority))
  return fams.map((f, i) => ({ f, i })).sort((a, b) => rank(a.f) - rank(b.f) || a.i - b.i).map((x) => x.f)
}

function folderTree<T extends TreeItem>(f: Folder<T>, o: Overrides, now: number, opts: TreeOptions, small: boolean): T_<T> {
  const fold = { viewAll: opts.expandAll, small, keptOpen: opts.keptOpen }
  const open = folderOpen(f as unknown as Folder<TreeItem>, o, now, fold)
  const kids: T_<T>[] = []
  if (open) {
    const all = !!opts.expandAll || !!opts.showAll?.has(f.key)
    const fams = families(f.items)
    const flat = fams.flatMap((fam, fi) => fam.map((it) => ({ fi, it })))
    // Which rows show: the first few, anything live or unread, and the parent
    // of any child that shows.
    const shown = flat.map(({ it }, i) => all || i < FOLDER_SHOWS || it.live || !!it.unread)
    flat.forEach(({ fi }, i) => {
      if (shown[i]) shown[flat.findIndex((x) => x.fi === fi)] = true
    })
    const hidden = shown.filter((s) => !s).length
    const branchOf = (it: T) => (f.multiBranch && !defaultBranch(it.branch) ? it.branch : undefined)
    fams.forEach((fam, fi) => {
      const base = flat.findIndex((x) => x.fi === fi)
      if (!shown[base]) return
      const handoff = fam.length > 1
      const children = fam
        .slice(1)
        .filter((_, ci) => shown[base + 1 + ci])
        .map((c) => ({ node: { kind: 'session' as const, item: c, handoff, branch: branchOf(c), child: true }, kids: [] }))
      kids.push({ node: { kind: 'session', item: fam[0], handoff, branch: branchOf(fam[0]), child: false }, kids: children })
    })
    if (!opts.expandAll && (hidden > 0 || (all && f.items.length > FOLDER_SHOWS))) {
      kids.push({ node: { kind: 'more', key: f.key, hidden, all: hidden === 0 }, kids: [] })
    }
  }
  return { node: { kind: 'folder', key: f.key, folder: f, open }, kids }
}

/** Folders most urgent first, then most recently touched, then by name;
 *  Other last. */
export function sortFolders<T>(fs: Folder<T>[]): Folder<T>[] {
  return [...fs].sort(
    (a, b) =>
      Number(a.other) - Number(b.other) ||
      a.urgency - b.urgency ||
      b.touched - a.touched ||
      a.label.toLowerCase().localeCompare(b.label.toLowerCase()),
  )
}

function machineTree<T extends TreeItem>(m: MachineIn<T>, o: Overrides, now: number, opts: TreeOptions, single: boolean): T_<T> {
  const key = machineKey(m.id)
  const small = single && m.items.length <= SMALL
  const folders = sortFolders(buildFolders(m.id, m.items))
  const rollup = rollupOf(m.items)
  const open = machineOpen(key, o, m.self || anyRollup(rollup) || small, { viewAll: opts.expandAll, keptOpen: opts.keptOpen }, m.reach)
  const node: Node<T> = {
    kind: 'machine',
    key,
    id: m.id,
    label: m.label,
    reach: m.reach,
    laptop: m.laptop,
    self: m.self,
    open,
    rollup,
    empty: folders.length === 0,
  }
  return { node, kids: open ? folders.map((f) => folderTree(f, o, now, opts, small)) : [] }
}

function flatten<T>(t: T_<T>, machine: string, depth: number, rails: boolean[], first: boolean, out: Row<T>[]) {
  const n = t.kids.length
  out.push({ node: t.node, machine, depth, rails, kids: n > 0, first })
  t.kids.forEach((k, i) => flatten(k, machine, depth + 1, [...rails, i + 1 < n], i === 0, out))
}

/** The whole list. */
export function tree<T extends TreeItem>(
  machines: MachineIn<T>[],
  o: Overrides,
  now: number,
  opts: TreeOptions = {},
): Row<T>[] {
  const out: Row<T>[] = []
  const single = machines.length === 1
  for (const m of inMachineOrder(machines, (x) => x)) flatten(machineTree(m, o, now, opts, single), m.id, 0, [], false, out)
  return out
}

/** The keys of every machine and folder the rows show open, so ending
 *  "View all" with a fold can keep the rest open. */
export function openKeys<T>(rows: Row<T>[]): Set<string> {
  const out = new Set<string>()
  for (const r of rows) {
    if ((r.node.kind === 'machine' || r.node.kind === 'folder') && r.node.open) out.add(r.node.key)
  }
  return out
}

/** Whether a machine's name reads as a laptop, for its icon. */
export function looksLikeLaptop(label: string): boolean {
  const l = label.toLowerCase()
  return ['mac', 'book', 'laptop', 'air', 'thinkpad'].some((w) => l.includes(w))
}

/** The mark that leads a session's row: a bell while it waits for you, a
 *  ring while it works, a dot for a result nobody has opened, nothing for
 *  history. */
export type Mark = 'awaiting' | 'running' | 'unread' | null

export function markOf(it: { awaiting: boolean; running?: boolean; working: boolean; unread?: boolean; live: boolean }): Mark {
  if (it.awaiting) return 'awaiting'
  if (it.live && (it.running ?? it.working)) return 'running'
  if (it.unread) return 'unread'
  return null
}
