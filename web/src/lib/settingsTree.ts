// The Settings tree, as data (the desktop app's ui/settings/tree.rs): "App" and
// its pages (this device), then every machine with its own pages. Pure, so the
// fold rule and the order are tested without a DOM; SettingsTree.svelte draws
// what this returns.
//
// The fold rule is the owner's: the machine Settings is about is open, and
// every other machine is folded to one row. A machine opened or closed by hand
// stays that way, except that making a machine current opens it, which is the
// whole point of the rule.

import { inMachineOrder, type Reach } from './sidebarTree.ts'

export type Section =
  | 'appearance'
  | 'notifications'
  | 'machines'
  | 'accounts'
  | 'providers'
  | 'channels'
  | 'network'
  | 'unattended'
  | 'reviews'

/** This device's pages, in the tree's order. */
export const APP_PAGES: Section[] = ['appearance', 'notifications', 'machines']
/** Every machine's pages, in the tree's order. */
export const MACHINE_PAGES: Section[] = ['accounts', 'providers', 'network', 'channels', 'unattended', 'reviews']

/** A page's tinted square. */
export type Tint = 'blue' | 'green' | 'purple' | 'peach' | 'grey'
export const TINT: Record<Section, Tint> = {
  appearance: 'grey',
  notifications: 'peach',
  machines: 'green',
  accounts: 'blue',
  providers: 'blue',
  network: 'green',
  channels: 'purple',
  unattended: 'peach',
  reviews: 'grey',
}

export interface TreeMachine {
  id: string
  label: string
  reach: Reach
  laptop: boolean
  self: boolean
}

export type Node =
  | { kind: 'app' }
  | { kind: 'machine'; m: TreeMachine; open: boolean }
  | { kind: 'page'; machine: string | null; section: Section }

export interface Row {
  node: Node
  depth: number
  rails: boolean[]
  kids: boolean
}

/** Whether a machine shows its pages: the current one, unless folded by hand;
 *  any other only when opened by hand. */
export function machineOpen(id: string, current: string, byHand: Record<string, boolean>): boolean {
  return byHand[id] ?? id === current
}

/** What a machine is called in Settings: this one is "This computer", with
 *  its host name shown quietly beside it. */
export function machineName(m: { label: string; self: boolean }, here = 'This computer'): { name: string; host: string } {
  if (!m.self) return { name: m.label, host: '' }
  return { name: here, host: m.label && m.label !== here ? m.label : '' }
}

/** The whole tree, top to bottom. `current` is the id of the machine
 *  Settings is about. */
export function settingsRows(machines: TreeMachine[], current: string, byHand: Record<string, boolean>): Row[] {
  const out: Row[] = [{ node: { kind: 'app' }, depth: 0, rails: [], kids: true }]
  APP_PAGES.forEach((section, i) =>
    out.push({ node: { kind: 'page', machine: null, section }, depth: 1, rails: [i + 1 < APP_PAGES.length], kids: false }),
  )
  for (const m of inMachineOrder(machines, (x) => x)) {
    const open = machineOpen(m.id, current, byHand)
    out.push({ node: { kind: 'machine', m, open }, depth: 0, rails: [], kids: open })
    if (!open) continue
    MACHINE_PAGES.forEach((section, i) =>
      out.push({ node: { kind: 'page', machine: m.id, section }, depth: 1, rails: [i + 1 < MACHINE_PAGES.length], kids: false }),
    )
  }
  return out
}
