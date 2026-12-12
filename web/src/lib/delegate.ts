// A delegate tool call as the parent's conversation draws it (internal/delegate).
//
// Everything here is read from data already on the client: the call's own
// input says where the task went, the result says how it ended, and the child
// session (live list or Recent, matched on the tool_use id the server tagged
// it with) says whether it is still working. Pure, so the card is testable.

import type { DelegateTag, ToolResult } from './types'

export const DELEGATE_TOOL = 'mcp__kunai__delegate'

export interface DelegateInput {
  account: string
  model: string
  task: string
  mode: 'read' | 'edit'
  wait: boolean
}

export function delegateInput(input: unknown): DelegateInput {
  const i = (input ?? {}) as Record<string, unknown>
  const s = (v: unknown) => (typeof v === 'string' ? v : '')
  return {
    account: s(i.account),
    model: s(i.model),
    task: s(i.task),
    mode: i.mode === 'edit' ? 'edit' : 'read',
    wait: i.wait !== false,
  }
}

export type DelegatePhase = 'starting' | 'working' | 'answered' | 'failed' | 'stopped' | 'refused' | 'detached'

export interface DelegateView {
  phase: DelegatePhase
  // The words after "Delegated to Codex · gpt-6.3-astra · ", e.g. "Working",
  // "Answered in 13s", "Refused".
  status: string
  costUsd?: number
  // The delegate's own reply, from the result, when it answered.
  reply: string
  // The refusal or failure sentence.
  reason: string
}

const ANSWERED = /answered in ([0-9hms ]+?)(?: \(cost \$([0-9.]+))?[;.)]/
const STILL = /is still (running|working)/
const STARTED = /^Started delegate /

/** What the card says, from the result (if any) and the child's live tag. */
export function delegateView(result: ToolResult | undefined, child: DelegateTag | undefined): DelegateView {
  const v: DelegateView = { phase: 'starting', status: 'Starting', reply: '', reason: '' }
  const text = result ? String(result.content ?? '') : ''
  // The child's own state wins while it runs: a call that returned "still
  // running" (or that did not wait) is still working until the child says so.
  if (child?.state === 'running' || (!result && child)) {
    v.phase = 'working'
    v.status = 'Working'
    return v
  }
  if (!result) return v
  const head = text.split('\n')[0]
  if (result.isError) {
    if (/ was stopped /.test(head)) {
      v.phase = 'stopped'
      v.status = 'Stopped'
    } else if (/^Delegate /.test(head)) {
      v.phase = 'failed'
      v.status = 'Failed'
    } else {
      v.phase = 'refused'
      v.status = 'Not sent'
    }
    v.reason = head.replace(/^Delegate \S+ \([^)]*\) (was stopped|failed) after [^:]+: /, '')
    return v
  }
  if (STARTED.test(head) || STILL.test(head)) {
    // The call came back before the answer; without a live child tag we do not
    // know more, so say where to look rather than guess.
    if (child?.state === 'done') {
      v.phase = 'answered'
      v.status = 'Answered'
    } else if (child?.state === 'failed' || child?.state === 'stopped') {
      v.phase = child.state
      v.status = child.state === 'failed' ? 'Failed' : 'Stopped'
    } else {
      v.phase = 'detached'
      v.status = 'Running on its own'
    }
    return v
  }
  const m = head.match(ANSWERED)
  v.phase = 'answered'
  v.status = m ? `Answered in ${m[1].trim()}` : 'Answered'
  if (m?.[2]) v.costUsd = Number(m[2])
  const at = text.indexOf('\nIts reply:\n\n')
  v.reply = at >= 0 ? text.slice(at + '\nIts reply:\n\n'.length) : ''
  return v
}

/** "Codex · gpt-6.3-astra", from the child's tag when there is one (it knows
 *  the model the account really ran), else from the call's input. */
export function delegateTarget(input: DelegateInput, child: DelegateTag | undefined): string {
  const account = child?.account || input.account || 'another account'
  const model = child?.model || input.model
  return model && model !== account ? `${account} · ${model}` : account
}

// The child session a delegate call started, as the app knows it. Provided
// by the app through context (DELEGATES); the guest page provides nothing, so
// a guest sees the card but no way into the owner's other session.
export interface DelegateChild {
  machineId: string
  id: string
  tag: DelegateTag
  live: boolean
  // When the work being timed began (the child's running turn, or its
  // creation while it boots), unix ms; 0 when nothing is running.
  since: number
}

export interface DelegateResolver {
  find(toolUseId: string): DelegateChild | undefined
  open(c: DelegateChild): void
}

export const DELEGATES = Symbol('delegates')

/** nestDelegates reorders a list so every delegated session sits right after
 *  the session that delegated it (children in their original order), when
 *  that parent is in the same list on the same machine. A child whose parent
 *  is elsewhere keeps its place. Pure, so the sidebar's order is testable. */
export function nestDelegates<T>(rows: T[], key: (r: T) => { machineId: string; id: string; parent?: string }): T[] {
  const present = new Set(rows.map((r) => `${key(r).machineId}:${key(r).id}`))
  const kids = new Map<string, T[]>()
  const top: T[] = []
  for (const r of rows) {
    const k = key(r)
    const p = k.parent ? `${k.machineId}:${k.parent}` : ''
    if (p && present.has(p) && p !== `${k.machineId}:${k.id}`) {
      kids.set(p, [...(kids.get(p) ?? []), r])
    } else top.push(r)
  }
  const out: T[] = []
  for (const r of top) {
    out.push(r)
    out.push(...(kids.get(`${key(r).machineId}:${key(r).id}`) ?? []))
  }
  return out
}
