// Switching a session's account, twice in quick succession, must land on the
// second pick, and the account pill must say where the move is going while it
// happens rather than go on naming the old account.
//
// Two picks used to race on the server (both moves staged the transcript
// through one temp file and deleted each other's copy, so the session stayed
// where it was), and with nothing on screen during a move the old name read as
// a pick that had not taken, which is what invited the second pick. This drives
// a real session against a dev kunai (never the 8443 stable service) with at
// least three Claude accounts in its clis.json.
//
//   kunai -addr 127.0.0.1:8898 -data /tmp/kunai-acct-data
//   KUNAI_ACCOUNTS=Claude,work,Shobit node web/tests/accountswitch.spec.mjs
//
// It spends one short model turn on the first account. With
// KUNAI_DEAD_PROVIDER=Grok (a provider whose login is known to be dead here) it
// also checks that a move there is refused and the session stays put.

import { chromium } from 'playwright'

const ORIGIN = process.env.KUNAI_ORIGIN || 'http://127.0.0.1:8898'
const [FIRST, SECOND, THIRD] = (process.env.KUNAI_ACCOUNTS || 'Claude,work,Shobit').split(',')
// Optional: a provider whose login is known to be dead on this machine.
const DEAD = process.env.KUNAI_DEAD_PROVIDER || ''

const created = await (
  await fetch(`${ORIGIN}/api/sessions`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ cwd: '/tmp', cli: FIRST, model: 'haiku' }),
  })
).json()
const id = created.id
if (!id) throw new Error(`no session: ${JSON.stringify(created)}`)
const serverCli = async () =>
  (await (await fetch(`${ORIGIN}/api/sessions`)).json()).find((m) => m.id === id)?.cli

const browser = await chromium.launch()
try {
  const page = await browser.newPage({ viewport: { width: 1100, height: 760 } })
  await page.goto(`${ORIGIN}/${id}`)
  const box = page.locator('textarea[placeholder="Message Claude…"]')
  await box.waitFor({ timeout: 60000 })
  // A turn first, so the CLI has a transcript to carry across.
  await box.fill('Reply with the single word: one')
  await box.press('Enter')
  await page.waitForTimeout(500)
  await page.locator('button.stop').waitFor({ state: 'detached', timeout: 60000 })

  const pill = page.locator('.controls .modewrap').last().locator('.seg')
  const pick = async (name) => {
    await pill.click()
    await page.locator('.mode-pop.right button', { hasText: new RegExp(`^${name}$`) }).click()
  }

  await pick(SECOND)
  await page.waitForTimeout(150)
  await pick(THIRD)
  // While the move runs the pill names the destination.
  const during = (await pill.innerText()).trim()
  if (during !== `${THIRD}…` && during !== THIRD) {
    throw new Error(`during the move the pill read "${during}", want "${THIRD}…"`)
  }

  let settled = false
  for (let i = 0; i < 100 && !settled; i++) {
    await page.waitForTimeout(200)
    settled = (await pill.innerText()).trim() === THIRD && (await serverCli()) === THIRD
  }
  if (!settled) {
    throw new Error(`after two picks the pill reads "${(await pill.innerText()).trim()}" and the server "${await serverCli()}", want ${THIRD}`)
  }
  if (await page.locator('.actionbar .etext').count()) {
    throw new Error(`a switch failed: ${await page.locator('.actionbar .etext').innerText()}`)
  }
  console.log(`ok: two quick picks landed on ${THIRD}, and the pill said so while it moved`)

  // A provider whose login is dead must refuse the move and say so, leaving the
  // session where it was. It used to answer 200, move the session onto a
  // provider that could not answer, and leave the first prompt to come back as
  // an API error.
  if (DEAD) {
    await pick(DEAD)
    const err = page.locator('.actionbar .etext')
    await err.waitFor({ timeout: 30000 })
    const said = await err.innerText()
    if (!/sign in again/i.test(said)) throw new Error(`the refusal read "${said}", want how to sign in again`)
    await page.waitForTimeout(300)
    const now = (await pill.innerText()).trim()
    if (now !== THIRD || (await serverCli()) !== THIRD) {
      throw new Error(`after a refused move the pill reads "${now}" and the server "${await serverCli()}", want ${THIRD}`)
    }
    console.log(`ok: a move to ${DEAD} was refused with "${said}", and the session stayed on ${THIRD}`)
  }
} finally {
  await browser.close()
  await fetch(`${ORIGIN}/api/sessions/${id}`, { method: 'DELETE' })
}
