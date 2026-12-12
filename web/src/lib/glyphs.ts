// The glyphs of the sidebar and the New session screen: the desktop app's
// own icon set (desktop/assets/icons/a-*.svg), drawn on a 24 grid with round
// joins, so the two clients draw the same marks. Static markup, rendered by
// Glyph.svelte.

export interface GlyphDef {
  vb: string
  /** Stroke width on its grid. */
  w: number
  body: string
}

export const GLYPHS: Record<string, GlyphDef> = {
  'account': { vb: '0 0 24 24', w: 1.65, body: '<circle cx="12" cy="12" r="9"/><circle cx="12" cy="10" r="3"/><path d="M5.7 18.3a7.2 6.3 0 0 1 12.6 0"/>' },
  'auto': { vb: '0 0 24 24', w: 1.65, body: '<path d="M3 7h4m5 0h9M3 17h9m5 0h4"/><circle cx="9.5" cy="7" r="2.5"/><circle cx="14.5" cy="17" r="2.5"/>' },
  'bell': { vb: '0 0 24 24', w: 1.65, body: '<path d="M5.6 10a6.4 6.4 0 0 1 12.8 0c0 3.6 1.9 4.2 1.9 6.6H3.7c0-2.4 1.9-3 1.9-6.6ZM9.5 19a2.9 2.9 0 0 0 5 0"/>' },
  'bell-b': { vb: '0 0 24 24', w: 1.8, body: '<path d="M5.6 10a6.4 6.4 0 0 1 12.8 0c0 3.6 1.9 4.2 1.9 6.6H3.7c0-2.4 1.9-3 1.9-6.6ZM9.5 19a2.9 2.9 0 0 0 5 0"/>' },
  'bell-s': { vb: '0 0 24 24', w: 1.95, body: '<path d="M5.6 10a6.4 6.4 0 0 1 12.8 0c0 3.6 1.9 4.2 1.9 6.6H3.7c0-2.4 1.9-3 1.9-6.6ZM9.5 19a2.9 2.9 0 0 0 5 0"/>' },
  'browse': { vb: '0 0 24 24', w: 1.65, body: '<path d="M2 18V6a1.5 1.5 0 0 1 1.5-1.5H9L11.5 7H18q2 0 2 2v2M2 18l3-7h17l-3 8H3Z"/>' },
  'check-2': { vb: '0 0 24 24', w: 2, body: '<path d="m4 12 5 5L20 6"/>' },
  'close': { vb: '0 0 24 24', w: 1.65, body: '<path d="m5 5 14 14M19 5 5 19"/>' },
  'desktop': { vb: '0 0 24 24', w: 1.65, body: '<rect x="2.5" y="3.5" width="19" height="13.5" rx="2"/><path d="M12 17v4m-4 0h8"/>' },
  'down-c': { vb: '0 0 24 24', w: 1.8, body: '<path d="m5.5 9 6.5 6.5L18.5 9"/>' },
  'up-c': { vb: '0 0 24 24', w: 1.8, body: '<path d="m5.5 15 6.5-6.5 6.5 6.5"/>' },
  'eye-b': { vb: '0 0 24 24', w: 1.8, body: '<path d="M1.7 12q10.3-14.2 20.6 0-10.3 14.2-20.6 0Z"/><circle cx="12" cy="12" r="3.2"/>' },
  'folder': { vb: '0 0 24 24', w: 1.65, body: '<path d="M3 6a1.5 1.5 0 0 1 1.5-1.5H10l2.5 2.8h7A1.5 1.5 0 0 1 21 8.8V18a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18Z"/>' },
  'git': { vb: '0 0 24 24', w: 1.65, body: '<path d="M6 3v13m0 0c7 0 12-2 12-8"/><circle cx="6" cy="18.5" r="2.5"/><circle cx="18" cy="5.5" r="2.5"/>' },
  'history': { vb: '0 0 24 24', w: 1.65, body: '<path d="M3 4v5h5M3.6 9A9 9 0 1 1 4 16m8-9v5l3.5 2"/>' },
  'laptop': { vb: '0 0 24 24', w: 1.65, body: '<rect x="3.5" y="4.5" width="17" height="12" rx="1.6"/><path d="M1.5 19.5h21"/>' },
  'more': { vb: '0 0 24 24', w: 1.65, body: '<path stroke-width="3" d="M5 12h.1M12 12h.1M19 12h.1"/>' },
  'panel': { vb: '0 0 24 24', w: 1.65, body: '<rect x="2.5" y="4" width="19" height="16" rx="2.5"/><path d="M9 4v16"/>' },
  'pin': { vb: '0 0 24 24', w: 1.65, body: '<path d="m14 2 8 8-1.8 1.8-2.2-.5-4.9 5 .3 3L12 20.7 3.3 12l1.4-1.4 3 .3 5-4.9-.5-2.2ZM8 16l-5.5 5.5"/>' },
  'plus': { vb: '0 0 24 24', w: 1.65, body: '<path d="M12 4v16M4 12h16"/>' },
  'plus-b': { vb: '0 0 24 24', w: 1.8, body: '<path d="M12 4v16M4 12h16"/>' },
  'right': { vb: '0 0 24 24', w: 1.65, body: '<path d="m9 6 6 6-6 6"/>' },
  'right-c': { vb: '0 0 24 24', w: 1.8, body: '<path d="m9 6 6 6-6 6"/>' },
  'ring-ns': { vb: '0 0 12 12', w: 1.7, body: '<path opacity=".2" d="M4.494 10.925A5.15 5.15 0 0 1 1.075 4.494"/><path d="M1.075 4.494A5.15 5.15 0 1 1 4.494 10.925"/>' },
  'search-b': { vb: '0 0 24 24', w: 1.8, body: '<circle cx="10.5" cy="10.5" r="7.3"/><path d="m16 16 5 5"/>' },
  'server': { vb: '0 0 24 24', w: 1.65, body: '<rect x="3" y="3.5" width="18" height="7" rx="1.7"/><rect x="3" y="13.5" width="18" height="7" rx="1.7"/><path d="M7 7h.8M7 17h.8"/>' },
  'settings-b': { vb: '0 0 24 24', w: 1.8, body: '<circle cx="12" cy="12" r="3.25"/><path d="m10 2-.8 2.6-2 .9-2.5-.7-2 3.5 1.8 2v3.4l-1.8 2 2 3.5 2.5-.7 2 .9.8 2.6h4l.8-2.6 2-.9 2.5.7 2-3.5-1.8-2v-3.4l1.8-2-2-3.5-2.5.7-2-.9L14 2Z"/>' },
  'switch': { vb: '0 0 24 24', w: 1.65, body: '<path d="m7 9 5-5 5 5M7 15l5 5 5-5"/>' },
  'trash': { vb: '0 0 24 24', w: 1.65, body: '<path d="M3 6h18m-12 0V3h6v3M5 6l1.3 15h11.4L19 6M10 10v7m4-7v7"/>' },
  'up-send': { vb: '0 0 24 24', w: 1.9, body: '<path d="M12 20V4m-7 7 7-7 7 7"/>' },
  'usage-b': { vb: '0 0 24 24', w: 1.8, body: '<path d="M2 20h20M4 20v-7h5m0 7V8h5m0 12V3h5v17"/>' },
  'info': { vb: '0 0 24 24', w: 1.65, body: '<circle cx="12" cy="12" r="9"/><path d="M12 16v-5h-1M12 7.5h.1"/>' },
  'tree': { vb: '0 0 24 24', w: 1.65, body: '<path d="M6 3v13m0-4c3 0 8 0 8 4m3-11h6m-3-3v6"/><circle cx="6" cy="18.5" r="2.5"/><circle cx="14" cy="18.5" r="2.5"/>' },
  'codex': { vb: '0 0 24 24', w: 1.65, body: '<rect x="2" y="4" width="20" height="16" rx="5"/><path d="m7 9 3 3-3 3m6 0h4"/>' },
}
