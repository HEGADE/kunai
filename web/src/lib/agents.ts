// The subagent board as the composer shows it. Pure, so it is tested directly
// (web/tests/units.mjs).
//
// Two clocks are kept out of this on purpose. Elapsed comes from the server
// (elapsed_ms, measured when the board was sent) plus only the time since THIS
// device received it, so a phone whose clock disagrees with the machine still
// counts right. And "just finished" is when this device SAW an agent finish, not
// when it did: a tick flashing on a row that ended before you opened the
// session is noise, so an agent already finished in a hello is never shown.

import type { AgentInfo } from './types'

export interface LiveAgent extends AgentInfo {
  at: number // when this device received the row, ms
  doneAt?: number // when this device saw it finish, ms; 0 = before we looked
}

// How long a finished agent stays on the strip, so three becoming two reads as
// one finishing rather than one vanishing.
export const DONE_LINGER_MS = 4000

// Rows shown before the rest collapse into "+n more".
export const AGENT_ROWS = 3

// mergeBoard folds a new board into what is held.
export function mergeBoard(
  prev: LiveAgent[],
  next: AgentInfo[],
  now: number,
  fromHello: boolean,
): LiveAgent[] {
  const before = new Map(prev.map((a) => [a.id, a]))
  return next.map((a) => {
    const was = before.get(a.id)
    let doneAt: number | undefined
    if (!a.running) {
      if (was?.doneAt !== undefined) doneAt = was.doneAt
      else if (fromHello && !was) doneAt = 0
      else doneAt = now
    }
    return { ...a, at: now, doneAt }
  })
}

// visibleAgents is what the strip shows at `now`: everything running, plus what
// finished within the linger, in the order they started.
export function visibleAgents(board: LiveAgent[], now: number): LiveAgent[] {
  return board.filter(
    (a) => a.running || (a.doneAt !== undefined && a.doneAt > 0 && now - a.doneAt < DONE_LINGER_MS),
  )
}

export function elapsedMs(a: LiveAgent, now: number): number {
  return a.running ? a.elapsed_ms + Math.max(0, now - a.at) : a.elapsed_ms
}

// clock reads elapsed as m:ss, or h:mm:ss past an hour, in mono like every
// other number in the app.
export function clock(ms: number): string {
  const s = Math.floor(ms / 1000)
  const h = Math.floor(s / 3600)
  const m = Math.floor((s % 3600) / 60)
  const ss = String(s % 60).padStart(2, '0')
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`
}

// agentsLabel is the sidebar's count: "1 agent", "3 agents".
export function agentsLabel(n: number): string {
  return n === 1 ? '1 agent' : `${n} agents`
}

// A background command (a shell the CLI left running) reports with no kind;
// an agent carries its subagent type. The two are counted apart: "3 agents
// working" for one agent and two shell commands overstated what was going on.
export const isCommand = (a: { kind?: string }) => !a.kind

// summary is the one line the composer's pill says at rest, the desktop's
// words: what is running, counted by kind, and how many on the pill are done.
// Once nothing runs, all of them are finished. Never "for this turn": a
// background agent outlives its turn.
export function summary(rows: { kind?: string; running: boolean }[]): string {
  const running = rows.some((a) => a.running)
  const count = (cmd: boolean) => rows.filter((a) => isCommand(a) === cmd && (!running || a.running)).length
  const plural = (n: number, one: string, many: string) => (n === 1 ? `1 ${one}` : `${n} ${many}`)
  const na = count(false)
  const nc = count(true)
  const what =
    nc === 0 ? plural(na, 'agent', 'agents')
    : na === 0 ? plural(nc, 'command', 'commands')
    : `${plural(na, 'agent', 'agents')} · ${plural(nc, 'command', 'commands')}`
  const done = running ? rows.filter((a) => !a.running).length : 0
  const verb = !running ? 'finished' : nc === 0 ? 'working' : 'running'
  return done > 0 ? `${what} ${verb} · ${done} done` : `${what} ${verb}`
}

// longestMs is the pill's clock: the longest running one, or the longest of
// all once nothing runs.
export function longestMs(rows: LiveAgent[], now: number): number {
  const running = rows.some((a) => a.running)
  return Math.max(0, ...rows.filter((a) => a.running || !running).map((a) => elapsedMs(a, now)))
}

// kindWord names what a row is, in sentence case: "Command", or the agent's
// type ("general-purpose" -> "General purpose agent").
export function kindWord(a: { kind?: string }): string {
  if (isCommand(a)) return 'Command'
  const k = (a.kind ?? '').replace(/[-_]+/g, ' ').trim()
  if (!k) return 'Agent'
  const s = k.charAt(0).toUpperCase() + k.slice(1).toLowerCase()
  return /agent$/i.test(s) ? s : `${s} agent`
}

// activityLine is what a row is doing now, when that says something: its
// first line, without the `cd <dir> &&` the agent prepends to a command (the
// same boilerplate a Bash tool card drops), and nothing at all when it only
// repeats the title.
export function activityLine(a: { activity?: string; title?: string }): string {
  let s = (a.activity ?? '').split('\n')[0].trim()
  const m = s.match(/^(Running\s+)?cd\s+[^&]+&&\s*(.+)$/)
  if (m) s = (m[1] ?? '') + m[2]
  if (!s || s === (a.title ?? '').split('\n')[0].trim()) return ''
  return s
}
