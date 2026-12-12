// From a render_chart tool input to what the renderer draws: the parsed spec,
// the derived model (series and category order, scales), and the per-x values.
// Pure, so the units test it against the same fixtures the server uses.
//
// Parsing is defensive rather than validating: the server already refused a
// bad spec and told the model why, so anything that still fails to parse here
// (an old transcript, a hand-edited one) simply draws nothing and the tool
// card is shown instead.

import { key, niceScale, tickLabels, timeOf, parseTime, type Scale } from './scale.ts'

export const CHART_TOOL = 'mcp__kunai__render_chart'

export type ChartType = 'bar' | 'line' | 'area' | 'scatter' | 'pie'
export type FieldType = 'nominal' | 'ordinal' | 'quantitative' | 'temporal'

export interface Axis {
  field: string
  type?: FieldType
  label?: string
  unit?: string
}

export type Row = Record<string, unknown>

export interface ChartSpec {
  type: ChartType
  title: string
  x: Axis
  y: Axis
  series?: { field: string; label?: string }
  stack?: boolean
  rows: Row[]
}

export interface Model {
  xType: FieldType
  series: string[]
  categories?: string[]
  yDomain?: [number, number]
  yTicks?: string[]
  xDomain?: [number, number]
  xTicks?: string[]
}

const TYPES = new Set(['bar', 'line', 'area', 'scatter', 'pie'])

const isObj = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v)

function axisOf(v: unknown): Axis | null {
  if (!isObj(v) || typeof v.field !== 'string' || !v.field) return null
  const a: Axis = { field: v.field }
  if (typeof v.type === 'string') a.type = v.type as FieldType
  if (typeof v.label === 'string') a.label = v.label
  if (typeof v.unit === 'string') a.unit = v.unit
  return a
}

/** The spec, or null when it is not one this renderer can draw. */
export function parseSpec(input: unknown): ChartSpec | null {
  if (!isObj(input) || typeof input.type !== 'string' || !TYPES.has(input.type)) return null
  const x = axisOf(input.x)
  const y = axisOf(input.y)
  if (!x || !y || !Array.isArray(input.rows) || input.rows.length === 0) return null
  const rows = input.rows.filter(isObj) as Row[]
  if (rows.some((r) => typeof r[y.field] !== 'number' || !Number.isFinite(r[y.field] as number))) return null
  const spec: ChartSpec = {
    type: input.type as ChartType,
    title: typeof input.title === 'string' ? input.title : '',
    x,
    y,
    rows,
  }
  if (isObj(input.series) && typeof input.series.field === 'string' && input.series.field) {
    spec.series = { field: input.series.field }
    if (typeof input.series.label === 'string') spec.series.label = input.series.label
  }
  if (input.stack === true) spec.stack = true
  spec.x.type = resolveXType(spec)
  if (spec.x.type === 'temporal' && rows.some((r) => timeOf(r[x.field]) === null)) return null
  if (spec.x.type === 'quantitative' && rows.some((r) => typeof r[x.field] !== 'number')) return null
  return spec
}

/** The twin of resolveXType in internal/chart/spec.go. */
export function resolveXType(s: ChartSpec): FieldType {
  if (s.x.type) return s.x.type
  if (s.type === 'bar' || s.type === 'pie') return 'nominal'
  if (s.type === 'scatter') return 'quantitative'
  let allNum = true, allTime = true
  for (const r of s.rows) {
    const v = r[s.x.field]
    if (typeof v === 'number') allTime = false
    else if (typeof v === 'string') {
      allNum = false
      if (parseTime(v) === null) allTime = false
    } else {
      allNum = false
      allTime = false
    }
  }
  if (allNum) return 'quantitative'
  if (allTime) return 'temporal'
  return 'ordinal'
}

export function categorical(s: ChartSpec): boolean {
  return s.type === 'bar' || s.type === 'pie' || s.x.type === 'nominal' || s.x.type === 'ordinal'
}

export function seriesOf(s: ChartSpec): string[] {
  if (!s.series) return []
  const out: string[] = []
  for (const r of s.rows) {
    const k = key(r[s.series.field])
    if (!out.includes(k)) out.push(k)
  }
  return out
}

/** x's distinct values in drawing order: as given, or ascending for numbers and dates. */
export function categoriesOf(s: ChartSpec): string[] {
  const seen = new Map<string, number>()
  for (const r of s.rows) {
    const v = r[s.x.field]
    const k = key(v)
    if (seen.has(k)) continue
    let n = 0
    if (s.x.type === 'quantitative') n = typeof v === 'number' ? v : 0
    else if (s.x.type === 'temporal') n = timeOf(v) ?? 0
    seen.set(k, n)
  }
  const cs = [...seen.entries()]
  if (s.x.type === 'quantitative' || s.x.type === 'temporal') cs.sort((a, b) => a[1] - b[1])
  return cs.map((c) => c[0])
}

export interface Derived extends Model {
  y?: Scale
  x?: Scale
}

/** The twin of Derive in internal/chart/derive.go. */
export function derive(s: ChartSpec): Derived {
  const m: Derived = { xType: s.x.type as FieldType, series: seriesOf(s) }
  if (categorical(s)) m.categories = categoriesOf(s)
  if (s.type === 'pie') return m
  let lo = Infinity, hi = -Infinity
  if (s.stack) {
    const sums = new Map<string, number>()
    for (const r of s.rows) {
      const k = key(r[s.x.field])
      sums.set(k, (sums.get(k) ?? 0) + (r[s.y.field] as number))
    }
    for (const v of sums.values()) {
      lo = Math.min(lo, v)
      hi = Math.max(hi, v)
    }
  } else {
    for (const r of s.rows) {
      const v = r[s.y.field] as number
      lo = Math.min(lo, v)
      hi = Math.max(hi, v)
    }
  }
  const ys = niceScale(lo, hi, s.type === 'bar' || s.type === 'area')
  m.y = ys
  m.yDomain = [ys.lo, ys.hi]
  m.yTicks = tickLabels(ys, s.y.unit ?? '')
  if (s.x.type === 'quantitative' && !categorical(s)) {
    let a = Infinity, b = -Infinity
    for (const r of s.rows) {
      const v = r[s.x.field] as number
      a = Math.min(a, v)
      b = Math.max(b, v)
    }
    const xs = niceScale(a, b, false)
    m.x = xs
    m.xDomain = [xs.lo, xs.hi]
    m.xTicks = tickLabels(xs, s.x.unit ?? '')
  }
  if (s.x.type === 'temporal' && !categorical(s)) {
    let a = Infinity, b = -Infinity
    for (const r of s.rows) {
      const v = timeOf(r[s.x.field]) as number
      a = Math.min(a, v)
      b = Math.max(b, v)
    }
    m.xDomain = [a, b]
  }
  return m
}

/** One x position across every series: the values there, keyed by series
 *  ('' for a chart with no series). Used by the hover readout and the table. */
export interface Slot {
  key: string // x as a string, for labels
  pos: number // numeric position: category index, number, or epoch ms
  label: string // what the axis and tooltip call it
  values: Map<string, number>
}

/** Every distinct x in drawing order with each series' value there. */
export function slotsOf(s: ChartSpec, m: Model): Slot[] {
  const byKey = new Map<string, Slot>()
  const order = m.categories ?? categoriesOf(s)
  order.forEach((k, i) => byKey.set(k, { key: k, pos: i, label: k, values: new Map() }))
  for (const r of s.rows) {
    const v = r[s.x.field]
    const k = key(v)
    const slot = byKey.get(k)
    if (!slot) continue
    if (!m.categories) {
      slot.pos = s.x.type === 'temporal' ? (timeOf(v) ?? 0) : (v as number)
    }
    const sk = s.series ? key(r[s.series.field]) : ''
    slot.values.set(sk, r[s.y.field] as number)
  }
  return order.map((k) => byKey.get(k)!)
}

/** Every evenly spaced k-th index so labels of about `each` px fit in `span` px. */
export function thin(n: number, span: number, each: number): number[] {
  if (n <= 0) return []
  const fit = Math.max(1, Math.floor(span / Math.max(1, each)))
  const step = Math.max(1, Math.ceil(n / fit))
  const out: number[] = []
  for (let i = 0; i < n; i += step) out.push(i)
  return out
}
