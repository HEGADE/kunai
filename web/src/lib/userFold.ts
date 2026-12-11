// A long message you sent folds in the log: a pasted log or file put all of
// itself in the conversation, and getting past it meant scrolling for minutes
// through text you already know. Past FOLD_LINES lines (or FOLD_CHARS for one
// enormous line) it shows its first lines under a fade, with "Show all" saying
// how much is hidden. The desktop app folds at the same sizes (userfold.rs).

export const FOLD_LINES = 12
export const FOLD_CHARS = 2000
const SHOW_LINES = 10
const SHOW_CHARS = 900

export interface Fold {
  preview: string
  /** "312 lines", or the characters when it is one long line. */
  size: string
}

export function foldUser(text: string): Fold | null {
  const lines = text.split('\n')
  // A trailing newline is not a line of its own (Rust's str::lines agrees).
  if (lines.length > 1 && lines[lines.length - 1] === '') lines.pop()
  const chars = [...text].length
  if (lines.length <= FOLD_LINES && chars <= FOLD_CHARS) return null
  let preview = lines.slice(0, SHOW_LINES).join('\n')
  const cps = [...preview]
  if (cps.length > SHOW_CHARS) preview = cps.slice(0, SHOW_CHARS).join('') + '…'
  const size = lines.length > 1 ? `${lines.length} lines` : `${chars} characters`
  return { preview, size }
}
