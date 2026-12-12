// The categorical palette an agent-drawn chart colours its series with.
//
// Hue is spent here for the same reason the Usage page spends it: in a chart
// the colour IS the information, since a series is only told apart from its
// neighbour by it, and eight steps of gray do not separate. The first three
// slots are the Usage page's own agent hues (web/src/lib/agentColors.ts:
// Grok's blue, Claude's clay, Codex's green), then GLM's violet and Kimi's
// magenta, so nothing a reader learned on that page is contradicted by
// another. Three more were added by searching against the validator rather
// than by eye. The desktop app's ui/chart/palette.rs carries the same values
// in the same order; the two must change together.
//
// Validated with the dataviz validator, order as listed, against the desktop's
// cream canvas (#faf9f6), its K3 black (#000000) and this app's #0b0b0c:
//
//   lightness band  PASS (light and dark bands both)   chroma floor  PASS
//   CVD separation  PASS  worst adjacent green/clay dE 9.4 (deutan), target 8
//   normal vision   PASS  worst adjacent magenta/violet dE 15.9, floor 15
//   contrast        PASS  all eight >= 3:1 on all three surfaces
//
// The same hex serves light and dark, because every slot sits inside BOTH
// lightness bands; a separate dark step would have bought nothing the
// validator measures.
//
// Two caps come from the validator rather than taste, and the server's
// validator enforces both (internal/chart). A scatter puts EVERY pair of
// series side by side, and only the first four slots pass all-pairs, so a
// scatter takes four series. A pie is a ring, so its last slice touches its
// first: five slices keep every neighbour apart including the wrap
// (magenta back to blue, dE 15.9 CVD), six do not.

export const PALETTE = [
  '#3987e5', // blue
  '#d95926', // clay
  '#199e70', // green
  '#a030b0', // violet
  '#d55181', // magenta
  '#6f62e0', // indigo
  '#b8860b', // ochre
  '#0f9bb0', // teal
] as const

/** The colour for the i-th series in first-appearance order. Fixed, never cycled:
 *  the server refuses a ninth series, so this never has to invent one. */
export function seriesColor(i: number): string {
  return PALETTE[Math.max(0, i) % PALETTE.length]
}
