// The delegate card's reading of a delegate tool call. Plain node:
//   node web/tests/delegate.mjs
// The result texts are the server's own (internal/delegate Report), copied
// from a real run against Codex.

import { delegateInput, delegateView, delegateTarget, nestDelegates } from '../src/lib/delegate.ts'

let pass = 0
const fails = []
function eq(name, got, want) {
  if (JSON.stringify(got) === JSON.stringify(want)) pass++
  else fails.push(`${name}\n     got  ${JSON.stringify(got)}\n     want ${JSON.stringify(want)}`)
}
const res = (content, isError = false) => ({ content, isError, truncated: false })

const input = delegateInput({ account: 'Codex', model: 'gpt-6.3-astra', task: 'Read calc.py', mode: 'read' })
eq('input', input, { account: 'Codex', model: 'gpt-6.3-astra', task: 'Read calc.py', mode: 'read', wait: true })
eq('defaults', delegateInput({ account: 'X', task: 't', wait: false }).wait, false)
eq('target from input', delegateTarget(input, undefined), 'Codex · gpt-6.3-astra')
eq('target from tag', delegateTarget(delegateInput({ account: 'Codex' }), { account: 'Codex', model: 'gpt-6.2-sol', mode: 'read', state: 'done' }), 'Codex · gpt-6.2-sol')

eq('no result, no child', delegateView(undefined, undefined).phase, 'starting')
eq('no result, child running', delegateView(undefined, { account: 'Codex', mode: 'read', state: 'running' }).status, 'Working')

const answered = delegateView(res('Delegate d25 (Codex · gpt-6.3-astra, read) answered in 13s (cost $0.12; tokens 22.7k new, 0 cached, 340 out).\n\nIts reply:\n\nAll three functions raise.'), { account: 'Codex', mode: 'read', state: 'done' })
eq('answered status', [answered.phase, answered.status, answered.costUsd, answered.reply], ['answered', 'Answered in 13s', 0.12, 'All three functions raise.'])
eq('answered with no cost', delegateView(res('Delegate d (Codex, read) answered in 1m 4s.\n\nIts reply:\n\nok'), undefined).status, 'Answered in 1m 4s')

const refused = delegateView(res('Codex is out of quota until Dec 12 18:00. Pick another account, or wait.', true), undefined)
eq('refused', [refused.phase, refused.status, refused.reason], ['refused', 'Not sent', 'Codex is out of quota until Dec 12 18:00. Pick another account, or wait.'])
const stopped = delegateView(res('Delegate d (Codex, read) was stopped after 4s: the session that asked for it was stopped.', true), undefined)
eq('stopped', [stopped.phase, stopped.reason], ['stopped', 'the session that asked for it was stopped.'])
eq('failed', delegateView(res('Delegate d (Codex, read) failed after 9s: the turn ended in an error.', true), undefined).phase, 'failed')

const later = res('Delegate d (Codex, read) is still running after 20m. It keeps working; call delegate_status with id "d" to collect the answer later.')
eq('timed out, child working', delegateView(later, { account: 'Codex', mode: 'read', state: 'running' }).phase, 'working')
eq('timed out, child done', delegateView(later, { account: 'Codex', mode: 'read', state: 'done' }).phase, 'answered')
eq('no-wait, child gone', delegateView(res('Started delegate d (Codex, read). It is working now; call delegate_status with this id to collect the answer.'), undefined).phase, 'detached')

const rows = [
  { machineId: 'a', id: 'c1', parent: 'p' },
  { machineId: 'a', id: 'x' },
  { machineId: 'a', id: 'p' },
  { machineId: 'a', id: 'c2', parent: 'p' },
  { machineId: 'b', id: 'orphan', parent: 'p' },
]
eq('nest', nestDelegates(rows, (r) => r).map((r) => r.id), ['x', 'p', 'c1', 'c2', 'orphan'])

if (fails.length) {
  console.error(fails.join('\n'))
  console.error(`${fails.length} failed, ${pass} passed`)
  process.exit(1)
}
console.log(`ok  ${pass} delegate checks`)
