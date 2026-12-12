// The theme's pure rules, apart from the store (theme.svelte.ts) so they can
// be unit-tested in plain node.

export type ThemeChoice = 'light' | 'dark' | 'system'
export type Theme = 'light' | 'dark'

export const THEME_KEY = 'kunai-theme'

/** The sweep, button to farthest corner: the desktop app's 550ms. */
export const REVEAL_MS = 550
/** Ease-out cubic: fast off the button, settling at the edges. */
export const REVEAL_EASE = 'cubic-bezier(0.33, 1, 0.68, 1)'

/** The stored choice, read defensively: anything unrecognised is light. */
export function parseChoice(v: string | null | undefined): ThemeChoice {
  return v === 'dark' || v === 'system' ? v : 'light'
}

/** What a choice comes to on a device whose system setting is `systemDark`. */
export function resolveTheme(choice: ThemeChoice, systemDark: boolean): Theme {
  if (choice === 'system') return systemDark ? 'dark' : 'light'
  return choice
}

/** The radius that covers the whole viewport from (x, y): the farthest corner. */
export function coverRadius(x: number, y: number, w: number, h: number): number {
  return Math.hypot(Math.max(x, w - x), Math.max(y, h - y))
}

