// Light, dark, or whatever this device is set to.
//
// Light is the default, and that is a rule rather than a preference: the app
// never opens dark unless somebody chose Dark, or chose System on a device
// that is dark. The choice is per device (localStorage), like the desktop
// app's, because a phone and a laptop are read in different light.
//
// index.html applies the stored choice before the first paint (an inline
// script, so a dark choice never flashes cream and a light one never flashes
// black); this module owns it from then on.
//
// Switching animates as the desktop app does (desktop/src/ui/shell/reveal.rs):
// going dark, the dark theme grows as a circle from the button that asked for
// it; going light, the dark one shrinks back into it. A second press
// mid-sweep runs the same circle back from the radius it had reached, so a
// reversal never jumps. Done with a view transition, whose new picture is the
// LIVE page, so the page stays usable while the circle moves. Where the
// browser has no view transitions, or the reader asked for reduced motion,
// the theme simply changes.

import {
  THEME_KEY,
  parseChoice,
  resolveTheme,
  coverRadius,
  REVEAL_MS,
  REVEAL_EASE,
  type ThemeChoice,
  type Theme,
} from './themeRule'

export { THEME_KEY, type ThemeChoice, type Theme }

function readStored(): ThemeChoice {
  try {
    return parseChoice(localStorage.getItem(THEME_KEY))
  } catch {
    return 'light'
  }
}

function systemDark(): boolean {
  return typeof matchMedia === 'function' && matchMedia('(prefers-color-scheme: dark)').matches
}

/** The page colour of each theme, for the browser's own chrome. */
const PAGE: Record<Theme, string> = { light: '#faf9f6', dark: '#000000' }

function paint(t: Theme) {
  const root = document.documentElement
  root.dataset.theme = t
  // The browser's chrome (status bar, address bar) follows the page; App's
  // theme-colour effect refines this for the nightly header.
  const tag = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]')
  if (tag) tag.content = PAGE[t]
}

type ViewTransition = { finished: Promise<void>; ready: Promise<void>; skipTransition(): void }
type DocWithVT = Document & { startViewTransition?: (cb: () => void) => ViewTransition }

class ThemeStore {
  choice = $state<ThemeChoice>('light')
  system = $state(false)
  /** What is on screen. During a sweep this is the theme being swept TO. */
  theme = $derived<Theme>(resolveTheme(this.choice, this.system))

  private sweep: { anim: Animation; from: Theme; to: Theme; reversed: boolean } | null = null

  init() {
    if (typeof document === 'undefined') return
    this.choice = readStored()
    this.system = systemDark()
    const mq = matchMedia('(prefers-color-scheme: dark)')
    mq.addEventListener?.('change', (e) => {
      this.system = e.matches
      if (this.choice === 'system') paint(this.theme)
    })
    paint(this.theme)
  }

  /** Settings' Light / Dark / System. Animated from `origin` when given. */
  set(choice: ThemeChoice, origin?: { x: number; y: number }) {
    const from = this.theme
    const to = resolveTheme(choice, this.system)
    this.choice = choice
    try {
      localStorage.setItem(THEME_KEY, choice)
    } catch {
      // Private mode: the choice holds for this visit.
    }
    if (from === to && !this.sweep) return
    this.go(from, to, origin)
  }

  /** The top bar's moon and sun: the other one, as an explicit choice. */
  toggle(origin?: { x: number; y: number }) {
    // Mid-sweep, a press is a reversal, not a new switch.
    if (this.sweep) {
      this.reverse()
      return
    }
    this.set(this.theme === 'dark' ? 'light' : 'dark', origin)
  }

  private reverse() {
    const s = this.sweep!
    s.reversed = !s.reversed
    s.anim.reverse()
    const target = s.reversed ? s.from : s.to
    this.choice = target
    try {
      localStorage.setItem(THEME_KEY, target)
    } catch {
      // ignore
    }
  }

  private go(from: Theme, to: Theme, origin?: { x: number; y: number }) {
    const doc = document as DocWithVT
    const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches
    if (this.sweep) {
      // A different choice while a sweep runs: finish at once on the answer.
      this.sweep.anim.finish()
      this.sweep = null
      paint(to)
      return
    }
    if (!origin || reduced || !doc.startViewTransition || from === to) {
      paint(to)
      return
    }
    const { x, y } = origin
    const r = coverRadius(x, y, innerWidth, innerHeight)
    const root = document.documentElement
    // The dark side is always the circle: going dark it grows on top of the
    // light page; going light the dark picture shrinks back into the button.
    const growing = to === 'dark'
    root.classList.toggle('reveal-shrink', !growing)
    const vt = doc.startViewTransition(() => paint(to))
    vt.ready
      .then(() => {
        const small = `circle(0px at ${x}px ${y}px)`
        const big = `circle(${r}px at ${x}px ${y}px)`
        const anim = root.animate(
          { clipPath: growing ? [small, big] : [big, small] },
          {
            duration: REVEAL_MS,
            easing: REVEAL_EASE,
            fill: 'forwards',
            pseudoElement: growing ? '::view-transition-new(root)' : '::view-transition-old(root)',
          },
        )
        const sweep = { anim, from, to, reversed: false }
        this.sweep = sweep
        // A reversed sweep ends on the theme it started from. Swapping the
        // live page back in the same frame the animation ends means the
        // swap happens with the circle at its own end state (closed when it
        // was growing, full when it was shrinking), so nothing jumps.
        anim.onfinish = () => {
          if (this.sweep === sweep && sweep.reversed) paint(from)
          if (this.sweep === sweep) this.sweep = null
        }
      })
      .catch(() => {
        this.sweep = null
      })
    vt.finished.finally(() => root.classList.remove('reveal-shrink'))
  }
}

export const themeStore = new ThemeStore()
