// The sidebar's session list as a tree: machine > folder > session, flattened
// into rows the sidebar draws top to bottom, each carrying its depth and which
// guide lines run past it. The desktop app's rules
// (desktop/src/api/sidebartree.rs and sidebar.rs), ported so the two clients
// fold, order and group the same way.
//
// Folding has defaults, because a list with every folder expanded buries the
// one you want: a folder with a session at work is always open (a session that
// needs you must never hide), any other folder is open only if something in it
// happened in the last week (a live session counts as now), and a machine is
// open. What the person opened or closed by hand wins over the default and is
// remembered.
//
// With one machine the machine level is skipped and folders are the roots.
//
// Pure, so the rules can be held by tests (web/tests/units.mjs).

import { groupLabel, type Groupable } from './grouping.ts'

/** Sessions a folder shows before "N more", live ones not counted against it:
 *  a live session always shows, even past this. */
export const FOLDER_SHOWS = 3
/** A folder untouched for longer than this starts closed. */
export const RECENT_MS = 7 * 86_400_000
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
  /** A live session (open in the server), rather than a past transcript. */
  live: boolean
  /** Doing something right now, or waiting on you. */
  working: boolean
  /** Stopped to ask you something. */
  awaiting: boolean
  /** When it last happened (unix ms); a live session is "now". */
  touched: number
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
}

/** Groups one machine's sessions into folders, in the order given (live ones
 *  first, so the folders with something live in them float to the top), with
 *  Other last whatever it holds. */
export function buildFolders<T extends TreeItem>(machine: string, items: T[]): Folder<T>[] {
  const out: Folder<T>[] = []
  for (const it of items) {
    const other = isOther(it)
    const label = other ? OTHER : groupLabel(it)
    let f = out.find((g) => g.label === label && g.other === other)
    if (!f) {
      f = { key: folderKey(machine, label), label, named: false, other, working: false, live: false, touched: 0, items: [] }
      out.push(f)
    }
    f.items.push(it)
    f.named ||= !!it.workspace?.trim()
    f.working ||= it.working
    f.live ||= it.live
    f.touched = Math.max(f.touched, it.touched)
  }
  return [...out.filter((f) => !f.other), ...out.filter((f) => f.other)]
}

/** Whether a folder shows its sessions. */
export function folderOpen(f: Folder<unknown>, o: Overrides, now: number): boolean {
  if (f.working) return true
  return o[f.key] ?? (f.touched > 0 && now - f.touched <= RECENT_MS)
}

export function machineOpen(key: string, o: Overrides): boolean {
  return o[key] ?? true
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
      needs: number
      working: number
      empty: boolean
    }
  | { kind: 'folder'; key: string; folder: Folder<T>; open: boolean }
  | { kind: 'session'; item: T }
  /** "N more" under a folder's newest, or "Show fewer" once it shows all. */
  | { kind: 'more'; key: string; hidden: number; all: boolean }

export interface Row<T> {
  node: Node<T>
  /** The machine this row is on. */
  machine: string
  depth: number
  /** For each guide column 0..depth: whether its line runs on below this row. */
  rails: boolean[]
  /** Has children shown under it, so its guide starts beneath its icon. */
  kids: boolean
}

interface T_<T> {
  node: Node<T>
  kids: T_<T>[]
}

export interface TreeOptions {
  /** Folders opened past their newest few. */
  showAll?: Set<string>
  /** Open everything and show every session: a search is a question about
   *  what is there, and folding the answer away would hide it. */
  expandAll?: boolean
  /** Reorders a folder's sessions before the cap applies (delegated sessions
   *  under their parent). */
  arrange?: <X>(items: X[]) => X[]
}

function folderTree<T extends TreeItem>(f: Folder<T>, o: Overrides, now: number, opts: TreeOptions): T_<T> {
  const open = opts.expandAll || folderOpen(f, o, now)
  const kids: T_<T>[] = []
  if (open) {
    const all = !!opts.expandAll || !!opts.showAll?.has(f.key)
    const items = opts.arrange ? opts.arrange(f.items) : f.items
    let hidden = 0
    items.forEach((it, i) => {
      if (all || it.live || i < FOLDER_SHOWS) kids.push({ node: { kind: 'session', item: it }, kids: [] })
      else hidden += 1
    })
    if (!opts.expandAll && (hidden > 0 || (all && items.length > FOLDER_SHOWS))) {
      kids.push({ node: { kind: 'more', key: f.key, hidden, all }, kids: [] })
    }
  }
  return { node: { kind: 'folder', key: f.key, folder: f, open }, kids }
}

function machineTree<T extends TreeItem>(m: MachineIn<T>, o: Overrides, now: number, opts: TreeOptions): T_<T> {
  const key = machineKey(m.id)
  const open = opts.expandAll || machineOpen(key, o)
  const folders = buildFolders(m.id, m.items)
  const node: Node<T> = {
    kind: 'machine',
    key,
    id: m.id,
    label: m.label,
    reach: m.reach,
    laptop: m.laptop,
    self: m.self,
    open,
    needs: m.items.filter((i) => i.awaiting).length,
    working: m.items.filter((i) => i.working).length,
    empty: folders.length === 0,
  }
  return { node, kids: open ? folders.map((f) => folderTree(f, o, now, opts)) : [] }
}

function flatten<T>(t: T_<T>, machine: string, depth: number, rails: boolean[], out: Row<T>[]) {
  const n = t.kids.length
  out.push({ node: t.node, machine, depth, rails, kids: n > 0 })
  t.kids.forEach((k, i) => flatten(k, machine, depth + 1, [...rails, i + 1 < n], out))
}

/** The whole list. */
export function tree<T extends TreeItem>(
  machines: MachineIn<T>[],
  o: Overrides,
  now: number,
  opts: TreeOptions = {},
): Row<T>[] {
  const out: Row<T>[] = []
  if (machines.length === 1) {
    const m = machines[0]
    for (const f of buildFolders(m.id, m.items)) flatten(folderTree(f, o, now, opts), m.id, 0, [], out)
    return out
  }
  for (const m of inMachineOrder(machines, (x) => x)) flatten(machineTree(m, o, now, opts), m.id, 0, [], out)
  return out
}

/** Whether a machine's name reads as a laptop, for its icon. */
export function looksLikeLaptop(label: string): boolean {
  const l = label.toLowerCase()
  return ['mac', 'book', 'laptop', 'air', 'thinkpad'].some((w) => l.includes(w))
}

/** The state a session's status square shows. */
export type Square = 'running' | 'awaiting' | 'rest' | 'ended'

export function squareFor(live: boolean, state: string): Square {
  if (!live) return 'ended'
  if (state === 'running') return 'running'
  if (state === 'awaiting_permission') return 'awaiting'
  return 'rest'
}
