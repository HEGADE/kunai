// A long paste becomes a chip rather than text in the box (the desktop app's
// composer/paste.rs). Pasting a log or a file put every line of it into the
// field, which then had to be scrolled through to find what you were writing
// about it, and into the conversation, where it had to be scrolled past. Past
// PASTE_LINES lines or PASTE_CHARS characters it is held as "Pasted text · 312
// lines" beside the attachments, opened by a tap to read it, and taken out with
// its ×.
//
// On Send the whole text goes to the agent after what was typed, each paste
// under a "Pasted text" heading in a fence longer than any it contains, so the
// model reads it as quoted material and not as more of the instruction.

export const PASTE_LINES = 20
export const PASTE_CHARS = 2000

export interface Pasted {
  id: number
  text: string
  lines: number
}

export function isLongPaste(text: string): boolean {
  return text.split('\n').length > PASTE_LINES || [...text].length > PASTE_CHARS
}

export function makePaste(id: number, text: string): Pasted {
  return { id, text, lines: text.replace(/\n+$/, '').split('\n').length }
}

/** "312 lines", or the characters when it is one long line. */
export function pasteSize(p: Pasted): string {
  return p.lines > 1 ? `${p.lines} lines` : `${[...p.text].length} characters`
}

function longestBacktickRun(s: string): number {
  let best = 0
  let run = 0
  for (const c of s) {
    run = c === '`' ? run + 1 : 0
    best = Math.max(best, run)
  }
  return best
}

/** What Send sends: the typed text, then each paste under its heading. */
export function assemblePaste(typed: string, pastes: Pasted[]): string {
  let out = typed.trim()
  for (const p of pastes) {
    const body = p.text.replace(/\n+$/, '')
    const fence = '`'.repeat(Math.max(longestBacktickRun(body), 2) + 1)
    if (out) out += '\n\n'
    out += `Pasted text:\n${fence}\n${body}\n${fence}`
  }
  return out
}

/** A sent message read back: what was typed, and each paste that rode along
 *  under its heading, so the conversation can show the paste as a chip again
 *  rather than as sixty lines of somebody's log. A message with no pastes comes
 *  back whole. */
export function splitPastes(message: string): { typed: string; pastes: Pasted[] } {
  const re = /(?:^|\n\n)Pasted text:\n(`{3,})\n([\s\S]*?)\n\1(?=\n\nPasted text:\n|$)/g
  const pastes: Pasted[] = []
  let first = -1
  let m: RegExpExecArray | null
  let n = 0
  while ((m = re.exec(message))) {
    if (first < 0) first = m.index
    pastes.push(makePaste(++n, m[2]))
  }
  if (!pastes.length) return { typed: message, pastes }
  return { typed: message.slice(0, first).trim(), pastes }
}
