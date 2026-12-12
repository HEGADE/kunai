<script lang="ts">
  // A chart an agent drew, as SVG. Everything it shows comes from the spec in
  // the tool call (lib/chart/model.ts derives the order and the scales, the
  // same way the server and the desktop app do); this file only places marks.
  //
  // The mark rules are the dataviz ones and each is load-bearing: bars cap at
  // 24px and round only their data end, touching marks are parted by a 2px gap
  // in the surface colour rather than an outline, lines are 2px, dots carry a
  // surface ring, gridlines are hairlines one step off the canvas, and text is
  // always in a text colour, never the series colour (a light hue is illegible
  // as text). Identity is never colour alone: two or more series get a legend,
  // and the Data table under the chart repeats every value.
  import { seriesColor } from '../../lib/chart/palette'
  import { axisTitle, formatValue, key } from '../../lib/chart/scale'
  import { derive, slotsOf, thin, type ChartSpec, type Slot } from '../../lib/chart/model'

  let { spec }: { spec: ChartSpec } = $props()

  let width = $state(640)
  const m = $derived(derive(spec))
  const slots: Slot[] = $derived(slotsOf(spec, m))
  const series = $derived(m.series.length ? m.series : [''])
  const multi = $derived(m.series.length > 1)
  const unit = $derived(spec.y.unit ?? '')
  const isPie = $derived(spec.type === 'pie')

  // --- layout -----------------------------------------------------------------
  const CH = 6.4 // px per character of an 11px tick label, near enough to place them
  const PLOT_H = $derived(width < 480 ? 180 : 220)
  const TOP = 22 // the y axis title rides above the plot
  const yTickW = $derived(Math.max(...(m.yTicks ?? ['0']).map((t) => t.length)) * CH + 10)
  const L = $derived(isPie ? 0 : Math.max(28, yTickW))
  const R = 10
  const PIE_H = 220
  const BOTTOM = 42 // x tick labels, then the x axis title
  const plotW = $derived(Math.max(120, width - L - R))
  const H = $derived(isPie ? PIE_H : TOP + PLOT_H + BOTTOM)

  const y0 = $derived(m.yDomain?.[0] ?? 0)
  const y1 = $derived(m.yDomain?.[1] ?? 1)
  const ys = (v: number) => TOP + PLOT_H - ((v - y0) / (y1 - y0 || 1)) * PLOT_H

  const band = $derived(plotW / Math.max(1, slots.length))
  // Where a slot sits along x: a band centre for categories, a linear position
  // for numbers and time.
  const xs = (s: Slot, i: number): number => {
    if (m.categories) return L + (i + 0.5) * band
    const [a, b] = m.xDomain ?? [0, 1]
    if (a === b) return L + plotW / 2
    return L + ((s.pos - a) / (b - a)) * plotW
  }
  const xsNum = (v: number): number => {
    const [a, b] = m.xDomain ?? [0, 1]
    return a === b ? L + plotW / 2 : L + ((v - a) / (b - a)) * plotW
  }

  // --- bars -------------------------------------------------------------------
  const GAP = 2
  const MAX_BAR = 24
  interface Rect { x: number; y: number; w: number; h: number; color: string; round: 'top' | 'bottom' | 'none' }

  function barPath(r: Rect): string {
    const rad = Math.min(4, r.w / 2, r.h)
    const { x, y, w, h } = r
    if (r.round === 'top') {
      return `M${x},${y + h}V${y + rad}Q${x},${y} ${x + rad},${y}H${x + w - rad}Q${x + w},${y} ${x + w},${y + rad}V${y + h}Z`
    }
    if (r.round === 'bottom') {
      return `M${x},${y}V${y + h - rad}Q${x},${y + h} ${x + rad},${y + h}H${x + w - rad}Q${x + w},${y + h} ${x + w},${y + h - rad}V${y}Z`
    }
    return `M${x},${y}h${w}v${h}h${-w}Z`
  }

  const bars = $derived.by((): Rect[] => {
    if (spec.type !== 'bar') return []
    const out: Rect[] = []
    const base = ys(0)
    slots.forEach((s, i) => {
      const cx = L + (i + 0.5) * band
      if (spec.stack) {
        const w = Math.min(MAX_BAR, band * 0.7)
        let acc = 0
        const parts = series.map((sk, si) => ({ si, v: s.values.get(sk) ?? 0 })).filter((p) => p.v > 0)
        parts.forEach((p, pi) => {
          const top = ys(acc + p.v)
          let bot = ys(acc)
          if (pi > 0) bot -= GAP
          acc += p.v
          if (bot - top <= 0) return
          out.push({ x: cx - w / 2, y: top, w, h: bot - top, color: seriesColor(p.si), round: pi === parts.length - 1 ? 'top' : 'none' })
        })
      } else {
        const n = series.length
        const w = Math.max(2, Math.min(MAX_BAR, (band * 0.75 - GAP * (n - 1)) / n))
        const groupW = n * w + (n - 1) * GAP
        series.forEach((sk, si) => {
          const v = s.values.get(sk)
          if (v === undefined) return
          const x = cx - groupW / 2 + si * (w + GAP)
          const yv = ys(v)
          if (v >= 0) out.push({ x, y: yv, w, h: Math.max(0, base - yv), color: seriesColor(si), round: 'top' })
          else out.push({ x, y: base, w, h: Math.max(0, yv - base), color: seriesColor(si), round: 'bottom' })
        })
      }
    })
    return out
  })

  // --- lines and areas ----------------------------------------------------------
  interface Pt { x: number; y: number; v: number; i: number }
  interface Path { color: string; line: string; area?: string; pts: Pt[]; si: number }

  const paths = $derived.by((): Path[] => {
    if (spec.type !== 'line' && spec.type !== 'area') return []
    const stacked = spec.type === 'area' && spec.stack
    const acc = slots.map(() => 0)
    return series.map((sk, si) => {
      const pts: Pt[] = []
      const lower: Pt[] = []
      slots.forEach((s, i) => {
        const v = s.values.get(sk)
        if (v === undefined && !stacked) return
        const val = v ?? 0
        const lo = stacked ? acc[i] : 0
        const hi = stacked ? acc[i] + val : val
        if (stacked) acc[i] = hi
        const x = xs(s, i)
        pts.push({ x, y: ys(hi), v: val, i })
        lower.push({ x, y: ys(lo), v: lo, i })
      })
      const line = pts.map((p, k) => `${k ? 'L' : 'M'}${p.x},${p.y}`).join('')
      let area: string | undefined
      if (spec.type === 'area' && pts.length) {
        area = line + lower.slice().reverse().map((p) => `L${p.x},${p.y}`).join('') + 'Z'
      }
      return { color: seriesColor(si), line, area, pts, si }
    })
  })
  const showDots = $derived(slots.length <= 16)

  // --- scatter ------------------------------------------------------------------
  interface Dot { x: number; y: number; color: string; row: number; si: number }
  const dots = $derived.by((): Dot[] => {
    if (spec.type !== 'scatter') return []
    return spec.rows.map((r, row) => {
      const si = spec.series ? Math.max(0, m.series.indexOf(key(r[spec.series.field]))) : 0
      return { x: xsNum(r[spec.x.field] as number), y: ys(r[spec.y.field] as number), color: seriesColor(si), row, si }
    })
  })

  // --- pie ----------------------------------------------------------------------
  const pieTotal = $derived(isPie ? spec.rows.reduce((a, r) => a + (r[spec.y.field] as number), 0) : 0)
  interface Slice { d: string; color: string; name: string; v: number; share: number }
  const slices = $derived.by((): Slice[] => {
    if (!isPie || pieTotal <= 0) return []
    const cx = width / 2, cy = PIE_H / 2, ro = PIE_H / 2 - 6, ri = ro * 0.6
    let a = -Math.PI / 2
    return (m.categories ?? []).map((name, i) => {
      const v = slots[i]?.values.get('') ?? 0
      const sweep = (v / pieTotal) * Math.PI * 2
      const a2 = a + sweep
      const large = sweep > Math.PI ? 1 : 0
      const p = (r: number, t: number) => `${cx + r * Math.cos(t)},${cy + r * Math.sin(t)}`
      // A single slice of the whole is a ring; an arc from a point to itself draws nothing.
      const d = sweep >= Math.PI * 2 - 1e-6
        ? `M${p(ro, 0)}A${ro},${ro} 0 1 1 ${p(ro, Math.PI)}A${ro},${ro} 0 1 1 ${p(ro, 0)}M${p(ri, 0)}A${ri},${ri} 0 1 0 ${p(ri, Math.PI)}A${ri},${ri} 0 1 0 ${p(ri, 0)}Z`
        : `M${p(ro, a)}A${ro},${ro} 0 ${large} 1 ${p(ro, a2)}L${p(ri, a2)}A${ri},${ri} 0 ${large} 0 ${p(ri, a)}Z`
      const out = { d, color: seriesColor(i), name, v, share: v / pieTotal }
      a = a2
      return out
    })
  })
  const pct = (f: number) => (f >= 0.995 || f < 0.005 ? (f * 100).toFixed(1) : Math.round(f * 100).toString()) + '%'

  // --- axes ---------------------------------------------------------------------
  const yTicks = $derived(
    (m.yTicks ?? []).map((label, i, all) => ({
      label,
      y: TOP + PLOT_H - (i / Math.max(1, all.length - 1)) * PLOT_H,
    })),
  )
  const xLabels = $derived.by((): { x: number; label: string }[] => {
    if (isPie) return []
    if (spec.type === 'scatter' || (spec.x.type === 'quantitative' && !m.categories)) {
      const t = m.xTicks ?? []
      const keep = thin(t.length, plotW, Math.max(...t.map((s) => s.length)) * CH + 14)
      return keep.map((k) => ({ x: L + (k / Math.max(1, t.length - 1)) * plotW, label: t[k] }))
    }
    const longest = Math.max(...slots.map((s) => s.label.length))
    const keep = thin(slots.length, plotW, longest * CH + 14)
    return keep.map((k) => ({ x: xs(slots[k], k), label: slots[k].label }))
  })

  // --- hover and keyboard --------------------------------------------------------
  let active = $state<number | null>(null)
  let svgEl = $state<SVGSVGElement>()

  function locate(e: PointerEvent): number | null {
    if (!svgEl) return null
    const r = svgEl.getBoundingClientRect()
    const px = ((e.clientX - r.left) / r.width) * width
    const py = ((e.clientY - r.top) / r.height) * H
    if (isPie) {
      const dx = px - width / 2, dy = py - PIE_H / 2
      const dist = Math.hypot(dx, dy)
      if (dist > PIE_H / 2 || dist < (PIE_H / 2 - 6) * 0.5) return null
      let t = Math.atan2(dy, dx) + Math.PI / 2
      if (t < 0) t += Math.PI * 2
      let acc = 0
      for (let i = 0; i < slices.length; i++) {
        acc += slices[i].share * Math.PI * 2
        if (t <= acc) return i
      }
      return null
    }
    if (spec.type === 'scatter') {
      let best: number | null = null, bd = 24
      for (const d of dots) {
        const dd = Math.hypot(d.x - px, d.y - py)
        if (dd <= bd) { bd = dd; best = d.row }
      }
      return best
    }
    if (px < L - 4 || px > L + plotW + 4) return null
    if (m.categories) return Math.max(0, Math.min(slots.length - 1, Math.floor((px - L) / band)))
    let best = 0, bd = Infinity
    slots.forEach((s, i) => {
      const d = Math.abs(xs(s, i) - px)
      if (d < bd) { bd = d; best = i }
    })
    return best
  }

  const count = $derived(isPie ? slices.length : spec.type === 'scatter' ? dots.length : slots.length)
  function onKey(e: KeyboardEvent) {
    if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
      e.preventDefault()
      const d = e.key === 'ArrowRight' ? 1 : -1
      // Scatter steps left to right, which is how a reader scans it.
      if (spec.type === 'scatter') {
        const order = dots.slice().sort((a, b) => a.x - b.x).map((d) => d.row)
        const at = active === null ? -1 : order.indexOf(active)
        active = order[Math.max(0, Math.min(order.length - 1, at + d))]
      } else {
        active = active === null ? (d > 0 ? 0 : count - 1) : Math.max(0, Math.min(count - 1, active + d))
      }
    } else if (e.key === 'Escape') {
      active = null
    }
  }

  interface Tip { x: number; y: number; head: string; rows: { color: string; name: string; value: string }[] }
  const tip = $derived.by((): Tip | null => {
    if (active === null) return null
    if (isPie) {
      const s = slices[active]
      if (!s) return null
      return { x: width / 2, y: 12, head: s.name, rows: [{ color: s.color, name: pct(s.share), value: formatValue(s.v, unit) }] }
    }
    if (spec.type === 'scatter') {
      const d = dots.find((d) => d.row === active)
      if (!d) return null
      const r = spec.rows[d.row]
      return {
        x: d.x, y: d.y,
        head: spec.series ? key(r[spec.series.field]) : '',
        rows: [
          { color: d.color, name: axisTitle(spec.y), value: formatValue(r[spec.y.field] as number, unit) },
          { color: '', name: axisTitle(spec.x), value: formatValue(r[spec.x.field] as number, spec.x.unit ?? '') },
        ],
      }
    }
    const s = slots[active]
    if (!s) return null
    const rows = series
      .map((sk, si) => ({ sk, si, v: s.values.get(sk) }))
      .filter((r) => r.v !== undefined)
      .map((r) => ({ color: seriesColor(r.si), name: r.sk, value: formatValue(r.v as number, unit) }))
    if (spec.stack && rows.length > 1) {
      let total = 0
      for (const v of s.values.values()) total += v
      rows.push({ color: '', name: 'Total', value: formatValue(total, unit) })
    }
    return { x: xs(s, active), y: TOP, head: s.label, rows }
  })

  const summary = $derived(
    `${spec.type} chart: ${spec.title}. ${isPie ? slices.length + ' slices' : slots.length + ' points'}` +
      (multi ? `, ${m.series.length} series` : '') + '. Use the arrow keys to read values; the Data table lists them all.',
  )
</script>

<div class="chart" bind:clientWidth={width}>
  {#if spec.title}<div class="title">{spec.title}</div>{/if}
  {#if multi || isPie}
    <ul class="legend">
      {#if isPie}
        {#each slices as s, i (i)}
          <li><span class="key" style="background:{s.color}"></span>{s.name}<span class="share">{pct(s.share)}</span></li>
        {/each}
      {:else}
        {#each m.series as name, i (i)}
          <li>
            {#if spec.type === 'line'}<span class="key line" style="background:{seriesColor(i)}"></span>
            {:else}<span class="key" style="background:{seriesColor(i)}"></span>{/if}
            {name}
          </li>
        {/each}
      {/if}
    </ul>
  {/if}

  <!-- Focusable so the arrow keys can walk the values with the same readout a
       pointer gets; the Data table below is the non-interactive equivalent. -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
  <div
    class="plot"
    tabindex="0"
    role="application"
    aria-roledescription="chart"
    aria-label={summary}
    onkeydown={onKey}
    onblur={() => (active = null)}
  >
    <svg
      bind:this={svgEl}
      width={width}
      height={H}
      viewBox="0 0 {width} {H}"
      aria-hidden="true"
      onpointermove={(e) => (active = locate(e))}
      onpointerleave={() => (active = null)}
    >
      {#if !isPie}
        <!-- y axis: title above, hairline grid, ticks at the left -->
        <text class="atitle" x={2} y={11}>{axisTitle(spec.y)}</text>
        {#each yTicks as t, i (i)}
          <line class="grid" class:zero={t.label === '0' || /^[-$€£¥₹]*0%?$/.test(t.label)} x1={L} x2={L + plotW} y1={t.y} y2={t.y} />
          <text class="tick" x={L - 8} y={t.y + 3.5} text-anchor="end">{t.label}</text>
        {/each}

        {#if spec.type === 'bar' && active !== null}
          <rect class="hoverband" x={L + active * band} y={TOP} width={band} height={PLOT_H} />
        {/if}
        {#if (spec.type === 'line' || spec.type === 'area') && active !== null && tip}
          <line class="cross" x1={tip.x} x2={tip.x} y1={TOP} y2={TOP + PLOT_H} />
        {/if}

        {#each bars as b, i (i)}
          <path d={barPath(b)} style="fill:{b.color}" />
        {/each}

        {#each paths as p (p.si)}
          {#if p.area}<path d={p.area} style="fill:{p.color}" class="wash" class:stacked={spec.stack} />{/if}
        {/each}
        {#each paths as p (p.si)}
          <path d={p.line} style="stroke:{p.color}" class="stroke" />
        {/each}
        {#each paths as p (p.si)}
          {#each p.pts as pt, k (k)}
            {#if (showDots && spec.type === 'line') || pt.i === active || k === p.pts.length - 1}
              <circle class="ring" cx={pt.x} cy={pt.y} r={6} />
              <circle cx={pt.x} cy={pt.y} r={4} style="fill:{p.color}" />
            {/if}
          {/each}
        {/each}

        {#each dots as d (d.row)}
          <circle class="ring" cx={d.x} cy={d.y} r={d.row === active ? 7 : 6} />
          <circle cx={d.x} cy={d.y} r={d.row === active ? 5 : 4} style="fill:{d.color}" />
        {/each}

        {#each xLabels as l, i (i)}
          <!-- Kept inside the frame: a continuous axis puts its first and last
               points on the plot's edges, and a centred label there hangs off. -->
          <text class="tick" x={Math.max((l.label.length * CH) / 2, Math.min(width - (l.label.length * CH) / 2, l.x))} y={TOP + PLOT_H + 16} text-anchor="middle">{l.label}</text>
        {/each}
        <text class="atitle" x={L + plotW / 2} y={H - 4} text-anchor="middle">{axisTitle(spec.x)}</text>
      {:else}
        {#each slices as s, i (i)}
          <path d={s.d} style="fill:{s.color}" class="slice" class:dim={active !== null && active !== i} />
        {/each}
        <text class="pietotal" x={width / 2} y={PIE_H / 2 + 5} text-anchor="middle">{formatValue(pieTotal, unit)}</text>
      {/if}
    </svg>

    {#if tip}
      <div
        class="tip"
        role="status"
        style="left:{Math.max(8, Math.min(width - 8, tip.x))}px; top:{tip.y}px"
        class:flip={tip.x > width * 0.6}
      >
        {#if tip.head}<div class="thead">{tip.head}</div>{/if}
        {#each tip.rows as r, i (i)}
          <div class="trow">
            {#if r.color}<span class="tkey" style="background:{r.color}"></span>{:else}<span class="tkey none"></span>{/if}
            <span class="tval">{r.value}</span>
            {#if r.name}<span class="tname">{r.name}</span>{/if}
          </div>
        {/each}
      </div>
    {/if}
  </div>
</div>

<style>
  .chart {
    position: relative;
    width: 100%;
    font-family: var(--sans);
  }
  .title {
    font-size: 13.5px;
    font-weight: 600;
    color: var(--text);
    margin-bottom: 6px;
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 14px;
    list-style: none;
    margin: 0 0 8px;
    padding: 0;
    font-size: 12px;
    color: var(--text-2);
  }
  .legend li {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .key {
    width: 10px;
    height: 10px;
    border-radius: 2px;
    flex: none;
  }
  .key.line {
    height: 2px;
    width: 12px;
    border-radius: 1px;
  }
  .share {
    color: var(--text-3);
    font-variant-numeric: tabular-nums;
  }
  .plot {
    position: relative;
    outline: none;
    border-radius: var(--r-sm);
  }
  .plot:focus-visible {
    box-shadow: 0 0 0 1px var(--border-2);
  }
  svg {
    display: block;
    overflow: visible;
    touch-action: pan-y;
  }
  .grid {
    stroke: var(--panel-3);
    stroke-width: 1;
    shape-rendering: crispEdges;
  }
  .grid.zero {
    stroke: var(--border-2);
  }
  .tick {
    fill: var(--text-3);
    font-size: 11px;
    font-variant-numeric: tabular-nums;
  }
  .atitle {
    fill: var(--text-3);
    font-size: 11px;
  }
  .stroke {
    fill: none;
    stroke-width: 2;
    stroke-linejoin: round;
    stroke-linecap: round;
  }
  .wash {
    opacity: 0.1;
  }
  .wash.stacked {
    opacity: 0.18;
  }
  .ring {
    fill: var(--bg);
  }
  .hoverband {
    fill: var(--text);
    opacity: 0.04;
  }
  .cross {
    stroke: var(--text-4);
    stroke-width: 1;
    shape-rendering: crispEdges;
  }
  .slice {
    stroke: var(--bg);
    stroke-width: 2;
    transition: opacity var(--t-fast) var(--ease);
  }
  .slice.dim {
    opacity: 0.45;
  }
  .pietotal {
    fill: var(--text-2);
    font-size: 13px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .tip {
    position: absolute;
    transform: translate(12px, 0);
    pointer-events: none;
    background: var(--panel-2);
    border: 1px solid var(--border);
    border-radius: var(--r-sm);
    padding: 7px 9px;
    font-size: 12px;
    min-width: 96px;
    max-width: 240px;
    z-index: 2;
  }
  .tip.flip {
    transform: translate(calc(-100% - 12px), 0);
  }
  .thead {
    color: var(--text-3);
    margin-bottom: 4px;
    overflow-wrap: anywhere;
  }
  .trow {
    display: flex;
    align-items: center;
    gap: 7px;
    line-height: 1.55;
  }
  .tkey {
    width: 10px;
    height: 2px;
    border-radius: 1px;
    flex: none;
  }
  .tkey.none {
    background: transparent;
  }
  .tval {
    color: var(--text);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .tname {
    color: var(--text-3);
    overflow-wrap: anywhere;
  }
</style>
