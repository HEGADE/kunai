// The chart arithmetic every renderer must do identically: where an axis starts
// and ends, which ticks it carries, how a number is written, how a date is
// read. This is the twin of internal/chart/scale.go (and of the desktop's
// ui/chart/scale.rs); the shared fixtures in internal/chart/testdata pin all
// three to the same answers, so change them together.

export interface Scale {
  lo: number
  hi: number
  step: number
  ticks: number[]
}

// Drops float noise (0.30000000000000004) by rounding to 12 significant digits.
function clean(v: number): number {
  const c = Number(v.toPrecision(12))
  return c === 0 ? 0 : c // no -0
}

/** A nice domain around [lo, hi] and about five ticks across it, at steps of
 *  1, 2, 2.5 or 5 times a power of ten. `zero` keeps 0 inside the domain, which
 *  a bar or an area needs: its length IS the value. */
export function niceScale(lo: number, hi: number, zero: boolean): Scale {
  if (zero) {
    lo = Math.min(lo, 0)
    hi = Math.max(hi, 0)
  }
  if (lo === hi) {
    let pad = Math.abs(lo) * 0.1
    if (pad === 0) pad = 1
    if (lo >= 0 && (zero || lo === 0)) {
      lo = 0
      hi = hi + pad
    } else {
      lo -= pad
      hi += pad
    }
  }
  const raw = (hi - lo) / 5
  let mag = Math.pow(10, Math.floor(Math.log10(raw)))
  // log10 is not exact at powers of ten everywhere; correct by hand, as Go does.
  if (mag * 10 <= raw) mag *= 10
  if (mag > raw) mag /= 10
  const r = raw / mag
  const m = r <= 1 ? 1 : r <= 2 ? 2 : r <= 2.5 ? 2.5 : r <= 5 ? 5 : 10
  const step = m * mag
  const k0 = Math.floor(lo / step + 1e-9)
  const k1 = Math.ceil(hi / step - 1e-9)
  const ticks: number[] = []
  for (let k = k0; k <= k1 + 1e-9; k++) ticks.push(clean(k * step))
  return { lo: clean(k0 * step), hi: clean(k1 * step), step, ticks }
}

function decimalsFor(step: number): number {
  for (let d = 0; d < 6; d++) {
    const p = step * Math.pow(10, d)
    if (Math.abs(p - Math.round(p)) < 1e-6 * Math.max(1, p)) return d
  }
  return 6
}

function compactUnit(maxAbs: number): [number, string] {
  if (maxAbs >= 1e9) return [1e9, 'B']
  if (maxAbs >= 1e6) return [1e6, 'M']
  if (maxAbs >= 1e4) return [1e3, 'K']
  return [1, '']
}

function fixed(v: number, d: number): string {
  const s = v.toFixed(d)
  return /^-[0.]*$/.test(s) ? s.slice(1) : s
}

function trim(s: string): string {
  return s.includes('.') ? s.replace(/0+$/, '').replace(/\.$/, '') : s
}

function group(s: string): string {
  const neg = s.startsWith('-')
  if (neg) s = s.slice(1)
  const i = s.indexOf('.')
  const int = i >= 0 ? s.slice(0, i) : s
  const frac = i >= 0 ? s.slice(i) : ''
  const out = int.replace(/\B(?=(\d{3})+(?!\d))/g, ',') + frac
  return neg ? '-' + out : out
}

const CURRENCY = new Set(['$', '€', '£', '¥', '₹'])

/** A currency before the number, a percent straight after, anything else after a space. */
export function withUnit(s: string, unit: string): string {
  if (!unit) return s
  if (CURRENCY.has(unit)) return s.startsWith('-') ? '-' + unit + s.slice(1) : unit + s
  if (unit === '%') return s + '%'
  return s + ' ' + unit
}

/** An axis tick carries only a currency or a percent; other units go in the axis title. */
export function tickUnit(s: string, unit: string): string {
  return CURRENCY.has(unit) || unit === '%' ? withUnit(s, unit) : s
}

/** Ticks in full under 10,000 and compact on an axis that reaches it, one style per axis. */
export function tickLabels(sc: Scale, unit: string): string[] {
  const maxAbs = Math.max(0, ...sc.ticks.map(Math.abs))
  const [div, suffix] = compactUnit(maxAbs)
  const d = decimalsFor(sc.step / div)
  return sc.ticks.map((t) => (t === 0 ? tickUnit('0', unit) : tickUnit(group(fixed(t / div, d)) + suffix, unit)))
}

/** One value for a tooltip or a table. */
export function formatValue(v: number, unit: string): string {
  const a = Math.abs(v)
  let s: string
  if (a >= 1e6) {
    const [div, suffix] = compactUnit(a)
    s = group(trim(fixed(v / div, 2))) + suffix
  } else if (a >= 1 || a === 0) {
    s = group(trim(fixed(v, 2)))
  } else {
    s = trim(fixed(v, 4))
  }
  return withUnit(s, unit)
}

export interface AxisLike {
  field: string
  label?: string
  unit?: string
}

/** "Latency (ms)": the axis label, with its unit when the ticks do not carry it. */
export function axisTitle(a: AxisLike): string {
  let t = a.label || a.field
  if (a.unit && !CURRENCY.has(a.unit) && a.unit !== '%') t += ` (${a.unit})`
  return t
}

const TIME_RE = /^(\d{4})-(\d{2})(?:-(\d{2})(?:[T ](\d{2}):(\d{2})(?::(\d{2})(?:\.\d+)?)?)?)?(Z|[+-]\d{2}:?\d{2})?$/

/** ISO 8601 to epoch milliseconds; a time with no zone is UTC everywhere. */
export function parseTime(s: string): number | null {
  const m = TIME_RE.exec(s.trim())
  if (!m) return null
  const n = (i: number, def: number) => (m[i] === undefined ? def : parseInt(m[i], 10))
  const y = n(1, 0), mo = n(2, 1), d = n(3, 1)
  const h = n(4, 0), mi = n(5, 0), sec = n(6, 0)
  if (mo < 1 || mo > 12 || d < 1 || d > 31 || h > 23 || mi > 59 || sec > 60) return null
  let ms = Date.UTC(y, mo - 1, d, h, mi, sec)
  const z = m[7]
  if (z && z !== 'Z') {
    const sign = z[0] === '-' ? -1 : 1
    const zz = z.slice(1).replace(':', '')
    ms -= sign * (parseInt(zz.slice(0, 2), 10) * 3600 + parseInt(zz.slice(2), 10) * 60) * 1000
  }
  return ms
}

/** A temporal x value: an ISO string, or a number already in epoch milliseconds. */
export function timeOf(v: unknown): number | null {
  if (typeof v === 'number') return v
  if (typeof v === 'string') return parseTime(v)
  return null
}

/** The string a value is grouped and labelled by; 2024 is "2024". */
export function key(v: unknown): string {
  if (typeof v === 'string') return v
  if (typeof v === 'number') return String(v)
  if (typeof v === 'boolean') return String(v)
  return ''
}
