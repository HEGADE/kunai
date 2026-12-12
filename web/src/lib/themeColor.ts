// The colour a mobile browser paints its own chrome with: the status bar behind
// the notch, and the address bar below. It follows the <meta name="theme-color">
// tag live, so it can track what is actually at the top of the screen instead of
// being fixed at build time.
//
// This matters on the nightly channel, where the sidebar header is a night-sky
// purple. Left at the app background, the status bar sat as a black band above a
// purple header, which reads as a rendering fault rather than a design.

// appTop is the ordinary top of the app: the canvas colour, matching --bg in
// each theme.
export const appTop = { light: '#faf9f6', dark: '#000000' } as const

// nightlyTop is the nightly header's top edge, sampled from the rendered
// gradient rather than picked from its stops. In dark it is the night sky
// (#2f2756 on the left to #231d41 on the right; a status bar is one flat
// colour, so this is the average, which puts the seam where it is least
// visible). In light the sky would be a black slab on a cream page, so the
// header is a pale lavender wash instead and this is its top.
export const nightlyTop = { light: '#ebe6f7', dark: '#2a234e' } as const

// themeColorFor is the rule, kept pure so it can be reasoned about without a DOM.
//
// On a phone a full-screen view -- an open session, or the Usage page -- covers
// the screen, and its header is the ordinary canvas: the sidebar's purple is
// nowhere in sight. Tinting the status bar for it then would be worse than not
// tinting at all, because the colour would belong to something the user cannot
// see. The test is "does something cover the sidebar", not "is a chat open",
// which is why the flag is not called chatOpen: a session was simply the only
// thing that could do it before Usage became a route.
export function themeColorFor(opts: { nightly: boolean; fullView: boolean; theme?: 'light' | 'dark' }): string {
  const t = opts.theme ?? 'light'
  return opts.nightly && !opts.fullView ? nightlyTop[t] : appTop[t]
}

// applyThemeColor writes the value into the document, creating the tag if a
// document somehow lacks it. Idempotent, so it is safe to call from an effect
// that runs on every state change.
export function applyThemeColor(color: string): void {
  if (typeof document === 'undefined') return
  let tag = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]')
  if (!tag) {
    tag = document.createElement('meta')
    tag.name = 'theme-color'
    document.head.appendChild(tag)
  }
  if (tag.content !== color) {
    tag.content = color
  }
}
