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
