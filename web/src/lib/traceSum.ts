// A subagent's trace, summarised "summary first" (the desktop app's
// api/tracesum.rs): what it is doing now, what it changed, what it read, what
// it ran (grouped by program), and its latest steps with what it said between
// them. Pure, so the panel only draws and every rule is a test.

export interface TraceBlock {
  type: string
  text?: string
  id?: string
  name?: string
  input?: unknown
}

export interface FileRef {
  path: string
  name: string
  dir: string
  /** Written fresh rather than edited. */
  fresh: boolean
}

export type Line =
  | { kind: 'step'; index: number; running: boolean; failed: boolean }
  | { kind: 'prose'; index: number; text: string }

export interface Summary {
  changed: FileRef[]
  read: FileRef[]
  /** [program, times], most used first. */
  ran: [string, number][]
  commands: number
  steps: number
  /** Every step and every piece of prose, in order; `index` is the block's. */
  lines: Line[]
  /** The step running now, by block index, if any. */
  now: number | null
}

type Obj = Record<string, unknown>
const obj = (v: unknown): Obj => (v && typeof v === 'object' ? (v as Obj) : {})
const str = (v: unknown) => (typeof v === 'string' ? v : '')

export function fileRef(path: string, fresh = false): FileRef {
  const p = path.replace(/\/+$/, '')
  const cut = p.lastIndexOf('/')
  const name = cut >= 0 ? p.slice(cut + 1) : p
  const dir = cut > 0 ? p.slice(0, cut).split('/').slice(-2).join('/') : ''
  return { path, name, dir, fresh }
}

/** The program a shell command runs: its first word, past any `cd x &&` and
 *  environment assignments. */
export function programOf(command: string): string {
  let c = command.trim()
  c = c.replace(/^cd\s+("[^"]*"|'[^']*'|\S+)\s*&&\s*/, '')
  const words = c.split(/\s+/).filter(Boolean)
  const w = words.find((x) => !/^[A-Za-z_][A-Za-z0-9_]*=/.test(x)) ?? ''
  return w.replace(/^.*\//, '')
}

export function summarize(blocks: TraceBlock[], done: (id: string) => { failed: boolean } | null): Summary {
  const out: Summary = { changed: [], read: [], ran: [], commands: 0, steps: 0, lines: [], now: null }
  const ran = new Map<string, number>()
  const seen = (list: FileRef[], path: string) => list.some((f) => f.path === path)
  blocks.forEach((b, index) => {
    if (b.type === 'text') {
      const t = (b.text ?? '').trim()
      if (t) out.lines.push({ kind: 'prose', index, text: t })
      return
    }
    if (b.type !== 'tool_use') return
    out.steps += 1
    const i = obj(b.input)
    const result = b.id ? done(b.id) : null
    const running = !result
    out.lines.push({ kind: 'step', index, running, failed: !!result?.failed })
    if (running) out.now = index
    const path = str(i.file_path) || str(i.notebook_path)
    switch (b.name) {
      case 'Edit':
      case 'MultiEdit':
      case 'NotebookEdit':
        if (path && !seen(out.changed, path)) out.changed.push(fileRef(path))
        break
      case 'Write':
        if (path && !seen(out.changed, path)) out.changed.push(fileRef(path, true))
        break
      case 'Read':
        if (path && !seen(out.read, path)) out.read.push(fileRef(path))
        break
      case 'Bash': {
        out.commands += 1
        const prog = programOf(str(i.command))
        if (prog) ran.set(prog, (ran.get(prog) ?? 0) + 1)
        break
      }
    }
  })
  out.ran = [...ran.entries()].sort((a, b) => b[1] - a[1])
  return out
}

/** The last `n` lines, never starting on prose that belongs to a step cut off
 *  above it. */
export function latest(lines: Line[], n: number): Line[] {
  if (lines.length <= n) return lines
  return lines.slice(lines.length - n)
}
