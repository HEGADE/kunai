// Grouping the flat item stream into turns for the chat view. A turn is one user
// message plus every assistant message that follows it until the next user
// message. Per turn we split the assistant blocks into the tool "activity" (which
// the view collapses) and the trailing "answer" text (which stays visible), and
// aggregate the files it changed for the footer.

import type { Item } from './chat.svelte'
import type { Attachment, Block, LoopStatus, ProjectInfo, ToolResult } from './types'
import { fileChangesOf, type FileChange } from './toolMeta'

export interface Turn {
  user?: string
  // The Seq of this turn's user message, which keys its pre-turn checkpoint (for
  // the revert affordance). Undefined for a synthetic turn (project/loop/compact).
  userSeq?: number
  // Files sent with the user message (metadata only).
  userFiles?: Attachment[]
  // Set when this entry is a codebase joining the session rather than a message.
  project?: ProjectInfo
  // Set when this entry is a compaction boundary rather than a message: the
  // conversation above it was replaced by a summary the model now carries.
  compact?: { preTokens: number; postTokens: number; trigger: string }
  // Set when this entry is the loop starting, going round again, or ending.
  loop?: LoopStatus
  // All assistant blocks in the turn, flattened in arrival order.
  blocks: Block[]
  hasAssistant: boolean
  toolCalls: number
  messages: number
  // Distinct tool names in the activity, capped for the header icon cluster.
  toolNames: string[]
  // Everything up to and including the last tool call (collapsed when idle).
  activity: Block[]
  // Trailing text blocks after the last tool call (the visible reply).
  answer: Block[]
  files: FileChange[]
  durationMs?: number
  tokens?: number
  newTokens?: number
  cachedTokens?: number
  outputTokens?: number
  costUsd?: number
}

const isText = (b: Block): boolean => b.type === 'text' && !!b.text

// kunai's own chart tool (internal/chart). Named here rather than imported from
// lib/chart so this module stays free of the renderer.
export const CHART_TOOL = 'mcp__kunai__render_chart'
// kunai's delegate tool (internal/delegate), drawn by DelegateCard.
export const DELEGATE_TOOL = 'mcp__kunai__delegate'

/** What a block is as a chart: not one, drawn (the server accepted it), refused
 *  (the server told the model what to fix), or pending (no answer yet). */
export function chartState(b: Block, results: Record<string, ToolResult>): 'none' | 'drawn' | 'refused' | 'pending' {
  if (b.type !== 'tool_use' || b.name !== CHART_TOOL) return 'none'
  const r = b.id ? results[b.id] : undefined
  if (!r) return 'pending'
  return r.isError ? 'refused' : 'drawn'
}

/** Whether a tool call is drawn in the reply itself rather than as a line of
 *  activity, while its turn is still running: a drawn chart, or a delegation
 *  (whose card says it is working and links to the session doing it). */
export function liveInReply(b: Block, results: Record<string, ToolResult>): boolean {
  if (b.type !== 'tool_use') return true
  return b.name === DELEGATE_TOOL || chartState(b, results) === 'drawn'
}

/** A block that belongs in the reply as it reads: prose, or a chart. A chart
 *  is part of the answer rather than a record of the work, so it is promoted
 *  out of the collapsed activity and never hides behind a click. Only a chart
 *  the server REFUSED stays in the activity, as an ordinary tool card. */
function isReply(b: Block, results: Record<string, ToolResult>): boolean {
  if (isText(b)) return true
  // A delegation is promoted for the same reason: it can run for minutes, and
  // the card is the way into the session doing the work. See DelegateCard.
  if (b.type === 'tool_use' && b.name === DELEGATE_TOOL) return true
  const c = chartState(b, results)
  return c === 'drawn' || c === 'pending'
}

/** A tool call that is part of the work (and so counts in the group). */
function isWork(b: Block, results: Record<string, ToolResult>): boolean {
  return b.type === 'tool_use' && !isReply(b, results)
}

export function groupTurns(items: Item[], results: Record<string, ToolResult> = {}): Turn[] {
  const turns: Turn[] = []
  let cur: Turn | null = null
  const start = (user?: string, userFiles?: Attachment[], userSeq?: number): Turn => {
    cur = {
      user,
      userFiles,
      userSeq,
      blocks: [],
      hasAssistant: false,
      toolCalls: 0,
      messages: 0,
      toolNames: [],
      activity: [],
      answer: [],
      files: [],
    }
    turns.push(cur)
    return cur
  }
  for (const it of items) {
    if (it.role === 'project') {
      // A project joins between turns; what Claude says next is its own turn.
      start(undefined).project = it.project
      cur = null
      continue
    }
    if (it.role === 'loop') {
      // The loop's own beats stand between turns: what Claude does next is its
      // own turn, exactly as with a project joining.
      start(undefined).loop = it.loop
      cur = null
      continue
    }
    if (it.role === 'compact') {
      // A boundary, not a message: it stands between turns like a project does.
      start(undefined).compact = {
        preTokens: it.preTokens,
        postTokens: it.postTokens,
        trigger: it.trigger,
      }
      cur = null
      continue
    }
    if (it.role === 'user') {
      start(it.text, it.attachments, it.seq)
    } else {
      const t = cur ?? start(undefined)
      t.hasAssistant = true
      t.blocks.push(...it.blocks)
      if (it.durationMs != null) t.durationMs = it.durationMs
      if (it.tokens != null) t.tokens = it.tokens
      if (it.newTokens != null) t.newTokens = it.newTokens
      if (it.cachedTokens != null) t.cachedTokens = it.cachedTokens
      if (it.outputTokens != null) t.outputTokens = it.outputTokens
      if (it.costUsd != null) t.costUsd = it.costUsd
    }
  }
  for (const t of turns) finalize(t, results)
  return turns
}

function finalize(t: Turn, results: Record<string, ToolResult>): void {
  const blocks = t.blocks
  let lastTool = -1
  for (let i = 0; i < blocks.length; i++) if (isWork(blocks[i], results)) lastTool = i
  t.toolCalls = blocks.filter((b) => isWork(b, results)).length
  // Charts the model drew BEFORE its last piece of work lead the answer, in the
  // order drawn: the prose around them is collapsed with the activity, but the
  // picture is the point and stays in view.
  // A delegation is promoted the same way, so its card is never collapsed.
  const lifted = (b: Block) => b.type === 'tool_use' && isReply(b, results)
  const charts = (bs: Block[]) => bs.filter(lifted)
  if (lastTool >= 0) {
    t.activity = blocks.slice(0, lastTool + 1).filter((b) => !lifted(b))
    t.answer = [...charts(blocks.slice(0, lastTool + 1)), ...blocks.slice(lastTool + 1).filter((b) => isReply(b, results))]
  } else {
    t.answer = blocks.filter((b) => isReply(b, results))
  }
  t.messages = t.activity.filter(isText).length
  const names: string[] = []
  for (const b of t.activity) {
    if (b.type === 'tool_use' && b.name && !names.includes(b.name)) names.push(b.name)
  }
  t.toolNames = names.slice(0, 5)
  t.files = fileChangesOf(blocks)
}
