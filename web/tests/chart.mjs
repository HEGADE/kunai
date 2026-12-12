// The web chart renderer's arithmetic against the fixtures the server's own
// tests use (internal/chart/testdata), so the Go validator, this renderer and
// the desktop's cannot drift apart. Plain node:
//   node web/tests/chart.mjs

import { readFileSync, readdirSync } from 'node:fs'
import { join, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'
import { niceScale, tickLabels, formatValue, parseTime } from '../src/lib/chart/scale.ts'
import { parseSpec, derive, slotsOf, thin } from '../src/lib/chart/model.ts'

const here = dirname(fileURLToPath(import.meta.url))
const td = join(here, '../../internal/chart/testdata')

let pass = 0
const fails = []
function eq(name, got, want) {
  if (JSON.stringify(got) === JSON.stringify(want)) pass++
  else fails.push(`${name}\n     got  ${JSON.stringify(got)}\n     want ${JSON.stringify(want)}`)
}

const fmt = JSON.parse(readFileSync(join(td, 'format.json'), 'utf8'))
for (const c of fmt.values) eq(`formatValue(${c.v}, ${c.unit})`, formatValue(c.v, c.unit), c.want)
for (const c of fmt.scales) {
  const sc = niceScale(c.lo, c.hi, c.zero)
  eq(`niceScale(${c.lo}, ${c.hi}, ${c.zero})`, [[sc.lo, sc.hi], tickLabels(sc, c.unit)], [c.domain, c.ticks])
}
for (const c of fmt.times) eq(`parseTime(${c.s})`, parseTime(c.s), c.want)

const dir = join(td, 'fixtures')
for (const f of readdirSync(dir).filter((f) => f.endsWith('.json'))) {
  const fx = JSON.parse(readFileSync(join(dir, f), 'utf8'))
  if (!fx.valid) continue
  const spec = parseSpec(fx.spec)
  if (!spec) {
    fails.push(`${f}: a valid spec did not parse`)
    continue
  }
  const m = derive(spec)
  const got = { xType: m.xType, series: m.series }
  for (const k of ['categories', 'yDomain', 'yTicks', 'xDomain', 'xTicks']) if (m[k] !== undefined) got[k] = m[k]
  eq(`${f} model`, got, fx.model)
  // Every row lands in exactly one slot.
  const slots = slotsOf(spec, m)
  eq(`${f} slots hold every row`, slots.reduce((n, s) => n + s.values.size, 0), spec.rows.length)
}

eq('a malformed spec does not parse', parseSpec({ type: 'bar', x: {}, y: { field: 'v' }, rows: [] }), null)
eq('a string y does not parse', parseSpec({ type: 'bar', title: 't', x: { field: 'a' }, y: { field: 'b' }, rows: [{ a: 'x', b: '1' }] }), null)
eq('thin keeps all when they fit', thin(5, 500, 40), [0, 1, 2, 3, 4])
eq('thin skips evenly when they do not', thin(10, 200, 40), [0, 2, 4, 6, 8])

if (fails.length) {
  console.error(`${fails.length} failed, ${pass} passed:\n  ` + fails.join('\n  '))
  process.exit(1)
}
console.log(`chart: ${pass} passed`)
