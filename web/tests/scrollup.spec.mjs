// Scrolling up while a reply streams must leave the reader where they put it.
//
// It used to snap back on every token: the follow logic decided "still at the
// bottom" from the scroll position, and a small nudge up was within its 90px
// band, so the next token pinned the view straight back. This drives a real
// session against a dev kunai (never the 8443 stable service), waits for a
// long reply to start streaming, nudges the view up by less than that band,
// and checks the view stays put while the reply keeps growing.
//
//   kunai -addr 127.0.0.1:8897 -data /tmp/kunai-st-data
//   node web/tests/scrollup.spec.mjs
//
// It spends one real model turn.

import { chromium } from 'playwright'

const ORIGIN = process.env.KUNAI_ORIGIN || 'http://127.0.0.1:8897'
const PROMPT =
  'Without using any tools, write a long essay of about 900 words on the history of the printing press, in many paragraphs.'

const res = await fetch(`${ORIGIN}/api/sessions`, {
  method: 'POST',
  headers: { 'content-type': 'application/json' },
  body: JSON.stringify({ cwd: '/tmp' }),
})
const created = await res.json()
const id = created.id
if (!id) throw new Error(`no session: ${JSON.stringify(created)}`)

const browser = await chromium.launch()
const page = await browser.newPage({ viewport: { width: 900, height: 640 } })
await page.goto(`${ORIGIN}/${id}`)
const box = page.locator('textarea[placeholder="Message Claude…"]')
await box.waitFor({ timeout: 60000 })
await box.fill(PROMPT)
await box.press('Enter')

const scroller = page.locator('.scroll').first()
const metrics = () =>
  scroller.evaluate((el) => ({ top: el.scrollTop, height: el.scrollHeight, client: el.clientHeight }))

// Wait until the reply overflows the view by a good margin, so there is room
// to scroll up and it is still streaming.
let m
for (let i = 0; i < 240; i++) {
  m = await metrics()
  if (m.height - m.client > 400) break
  await page.waitForTimeout(500)
}
if (m.height - m.client <= 400) throw new Error('the reply never overflowed the view')

// A small nudge up, inside the old 90px band, over the conversation.
const b = await scroller.boundingBox()
await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2)
await page.mouse.wheel(0, -60)
await page.waitForTimeout(300)
const after = await metrics()
await page.waitForTimeout(2500)
const later = await metrics()

const grew = later.height > after.height
const held = Math.abs(later.top - after.top) < 2
const away = later.height - later.top - later.client > 30
const latest = await page.getByText('Latest', { exact: false }).count()
console.log(JSON.stringify({ after, later, grew, held, away, latestButtons: latest }))
await page.screenshot({ path: '/tmp/scrollup.png' })

// Stop the turn and close the session either way.
await fetch(`${ORIGIN}/api/sessions/${id}`, { method: 'DELETE' }).catch(() => {})
await browser.close()

if (!grew) {
  console.log('INCONCLUSIVE  the reply stopped growing before the check')
  process.exit(2)
}
console.log(held && away ? 'PASS  the view held while the reply grew' : 'FAIL  the view was pulled back to the bottom')
process.exit(held && away ? 0 : 1)
