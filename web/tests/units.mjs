// Unit tests for the sidebar's pure helpers.
//
// Plain node, no test runner: node strips the types off a .ts import by itself,
// so this costs no dependency and runs anywhere the repo does. Run it with
//   node web/tests/units.mjs
//
// These functions were written as pure precisely so they could be exercised
// directly, and until now nothing did. Every threshold below is an off-by-one
// waiting to happen, and the group summary decides what the sidebar claims about
// agents nobody is watching, which is the worst thing to be wrong about quietly.

import { contextWindow, contextUsage } from '../src/lib/context.ts'
import { shortAgo, longAgo, secondsSince } from '../src/lib/reltime.ts'
import { groupSessions, groupStartTarget, projectName, visibleGroups } from '../src/lib/grouping.ts'
import { summarise, isAwaiting, isWorking } from '../src/lib/sidebar.ts'
import {
  chosenCli, isProvider, providerModelChoices, providerModelToSend, showEffort,
} from '../src/lib/spawnoptions.ts'
import {
  ordered,
  tally,
  sendLabel,
  headline,
  pad,
  step,
  fixOf,
  checkRows,
  emptyHeadline,
} from '../src/lib/reviewDeck.ts'
import { proseHtml } from '../src/lib/prose.ts'
import { clampTTL, splitDuration, expiryWords, MIN_TTL, MAX_TTL } from '../src/lib/duration.ts'
import {
  byAgent, byModel, compact, dailyCost, money, percent, pricedShare, totals,
  totalTokens, window_,
} from '../src/lib/usage.ts'
import { foldUser, FOLD_LINES, FOLD_CHARS } from '../src/lib/userFold.ts'
import {
  tree as sbTree, buildFolders, folderOpen, isContainer, isOther, inMachineOrder, looksLikeLaptop, OTHER, FOLDER_SHOWS, openKeys,
} from '../src/lib/sidebarTree.ts'
import { settingsRows, machineName, APP_PAGES, MACHINE_PAGES } from '../src/lib/settingsTree.ts'
import { summarize as traceSummary, programOf, latest as traceLatest } from '../src/lib/traceSum.ts'
import { isLongPaste, makePaste, pasteSize, assemblePaste, splitPastes } from '../src/lib/paste.ts'
import { parseChoice, resolveTheme, coverRadius } from '../src/lib/themeRule.ts'
import { themeColorFor } from '../src/lib/themeColor.ts'
import { mergeBoard, visibleAgents, elapsedMs, clock, agentsLabel, DONE_LINGER_MS, summary as agentSummary, kindWord, activityLine, longestMs } from '../src/lib/agents.ts'

let pass = 0
const fails = []
function eq(name, got, want) {
  const ok = JSON.stringify(got) === JSON.stringify(want)
  if (ok) pass++
  else fails.push(`${name}\n     got  ${JSON.stringify(got)}\n     want ${JSON.stringify(want)}`)
}

// --- provider context -------------------------------------------------------
const largeContext = { model: 'gpt-large', window: 1_000_000 }
eq('server capacity overrides the old GPT constant', contextWindow('gpt-large', largeContext), 1_000_000)
eq('large-context meter uses that capacity', contextUsage(68_100, 'gpt-large', largeContext).usedPct, 6.81)
eq('old server keeps conservative fallback', contextWindow('gpt-large'), 272_000)
eq('stale model metadata is ignored', contextWindow('gpt-small', largeContext), 272_000)
for (const window of [0, -1, NaN, Infinity, 1.5]) {
  eq(`invalid context window ${window}`, contextWindow('gpt-large', { model: 'gpt-large', window }), 272_000)
}
eq('separate machines can report different capacities', contextWindow('gpt-large', { model: 'gpt-large', window: 200_000 }), 200_000)
eq('server limit takes precedence over a one-million suffix', contextWindow('gpt-large[1m]', { model: 'gpt-large[1m]', window: 200_000 }), 200_000)
eq('over-full context stays clamped', contextUsage(1_200_000, 'gpt-large', largeContext).usedPct, 100)

// --- reltime ----------------------------------------------------------------
// A fixed "now" rather than Date.now(), so a slow machine cannot fail the suite.
const NOW = Date.parse('2026-07-26T12:00:00Z')
const at = (ms) => new Date(NOW - ms).toISOString()
const S = 1000, M = 60 * S, H = 60 * M, D = 24 * H

eq('shortAgo under a minute', shortAgo(at(59 * S), NOW), 'now')
eq('shortAgo at exactly a minute', shortAgo(at(60 * S), NOW), '1m')
eq('shortAgo just under an hour', shortAgo(at(59 * M + 59 * S), NOW), '59m')
eq('shortAgo at exactly an hour', shortAgo(at(60 * M), NOW), '1h')
eq('shortAgo just under a day', shortAgo(at(23 * H + 59 * M), NOW), '23h')
eq('shortAgo at exactly a day', shortAgo(at(24 * H), NOW), '1d')
eq('shortAgo at 29 days stays in days', shortAgo(at(29 * D), NOW), '29d')
eq('shortAgo at 30 days becomes months', shortAgo(at(30 * D), NOW), '1mo')
eq('shortAgo just under a year', shortAgo(at(359 * D), NOW), '11mo')
eq('shortAgo at a year', shortAgo(at(360 * D), NOW), '1y')
// A peer's clock can be ahead of ours; a negative age must not print "-3m".
eq('a future timestamp reads as now, not negative', shortAgo(at(-5 * M), NOW), 'now')
eq('an unparseable timestamp is empty, not NaN', shortAgo('not a date', NOW), '')
eq('secondsSince reports -1 for junk', secondsSince('', NOW), -1)
eq('longAgo says just now', longAgo(at(10 * S), NOW), 'just now')
eq('longAgo appends ago', longAgo(at(3 * D), NOW), '3d ago')

// --- grouping ---------------------------------------------------------------
const live = (over) => ({ machineId: 'm', cwd: '/home/a/kunai', state: 'idle', ...over })

eq('projectName takes the last segment', projectName('/home/a/kunai/'), 'kunai')
eq(
  'a worktree groups under its repository, not its own directory',
  groupSessions([live({ cwd: '/data/worktrees/kunai/fix', repo: '/home/a/kunai' })]).map((g) => g.label),
  ['kunai'],
)
eq(
  'a named workspace wins over the directory',
  groupSessions([live({ workspace: 'Platform' })]).map((g) => g.label),
  ['Platform'],
)
eq(
  'a group spanning two directories has no start target',
  groupStartTarget({
    key: 'w', label: 'w', named: true,
    items: [live({ workspace: 'w' }), live({ workspace: 'w', cwd: '/home/a/other' })],
  }),
  null,
)
eq(
  'a worktree does not cost its group the start button',
  groupStartTarget({
    key: 'kunai', label: 'kunai', named: false,
    items: [live(), live({ cwd: '/data/worktrees/kunai/fix', repo: '/home/a/kunai' })],
  }),
  { machineId: 'm', cwd: '/home/a/kunai' },
)

// --- group state summary ----------------------------------------------------
// Only running and awaiting_permission are counted. `starting` is deliberately
// not: a resumed session reads `starting` until its first prompt, so a summary
// that trusted it would announce work on a session sitting there doing nothing.
// A badge built on that exact field was tried once and reverted for lying.
eq('an idle folder says nothing', summarise([live(), live()]), '')
eq('a resumed session is not reported as working', summarise([live({ state: 'starting' })]), '')
eq('one running agent', summarise([live({ state: 'running' })]), '1 working')
eq('two running agents', summarise([live({ state: 'running' }), live({ state: 'running' })]), '2 working')
eq(
  'needing you is said even when something else is working',
  summarise([live({ state: 'running' }), live({ state: 'awaiting_permission' })]),
  '1 working · 1 needs you',
)
eq('needing you alone', summarise([live({ state: 'awaiting_permission' })]), '1 needs you')
eq('past sessions carry no state and count for nothing', summarise([{ machineId: 'm', cwd: '/x' }]), '')
eq('isAwaiting only for the gate', [isAwaiting(live({ state: 'awaiting_permission' })), isAwaiting(live({ state: 'running' }))], [true, false])
eq('isWorking only for a live turn', [isWorking(live({ state: 'running' })), isWorking(live({ state: 'starting' }))], [true, false])

// --- spawn options ----------------------------------------------------------
// The rules that decide what a "start a session" control offers. Written inline
// once, they ended up correct in the worktree dialog and absent from the New
// Session dialog, which went on offering Claude tiers beside a Codex account.
const CLIS = ['Claude', 'work', 'Codex', 'Grok']
const PM = { Codex: 'gpt-5.4', Grok: 'grok-4.5' }

eq('no account chosen means the machine default', chosenCli('', CLIS), 'Claude')
eq('an empty machine yields no account', chosenCli('', []), '')
eq('a provider is recognised from the model map alone', isProvider('Codex', PM), true)
eq('a Claude account is not', isProvider('work', PM), false)
eq('and neither is nothing', isProvider('', PM), false)
eq('a provider drops the effort control', showEffort('Grok', PM), false)
eq('a Claude account keeps it', showEffort('Claude', PM), true)

// A lapsed login or a proxy still starting returns nothing, and an empty control
// is the worst outcome there.
eq('an empty served list still shows the model it is on', providerModelChoices('grok-4.5', []), ['grok-4.5'])
eq('the current model is not listed twice', providerModelChoices('gpt-5.4', ['gpt-5.5', 'gpt-5.4']), ['gpt-5.5', 'gpt-5.4'])
eq('one the proxy omitted is put first', providerModelChoices('gpt-5.3', ['gpt-5.5']), ['gpt-5.3', 'gpt-5.5'])
eq('with nothing chosen, the served list stands', providerModelChoices('', ['a', 'b']), ['a', 'b'])

// Sending the provider model pins it for that provider's NEXT session too, so it
// must only be sent when something was actually chosen.
eq('unchanged provider model is not sent back', providerModelToSend('Codex', PM, 'gpt-5.4'), undefined)
eq('a changed one is', providerModelToSend('Codex', PM, 'gpt-5.5'), 'gpt-5.5')
eq('and never for a Claude account', providerModelToSend('Claude', PM, 'gpt-5.5'), undefined)
eq('nor when nothing is chosen', providerModelToSend('Codex', PM, ''), undefined)

// --- duration: how long a share link lives ---------------------------------
// The bounds have to match what the server enforces, or the dialog shows a
// number the server quietly changes underneath it.
eq("a too-short link is pulled up to the floor", clampTTL(60), MIN_TTL)
eq("zero too", clampTTL(0), MIN_TTL)
eq("a too-long one is pulled down to the ceiling", clampTTL(400 * 86400), MAX_TTL)
eq("a legal one is left alone", clampTTL(86400 + 4 * 3600 + 5 * 60), 101100)
eq("nonsense does not become NaN", clampTTL(NaN), MIN_TTL)

// The picker composes days/hours/minutes, so a stored share has to come apart
// into the same units it was made in.
eq("a composed duration round-trips", splitDuration(86400 + 4 * 3600 + 15 * 60), { days: 1, hours: 4, mins: 15 })
eq("zero splits to zero", splitDuration(0), { days: 0, hours: 0, mins: 0 })
eq("exact days carry no remainder", splitDuration(5 * 86400), { days: 5, hours: 0, mins: 0 })

// An expiry is stated as an instant, because "5 days" has to be added to the
// current time before it means anything and a weekday does not.
const NOON = new Date(2026, 6, 27, 12, 0, 0).getTime()
const starts = (s, p) => eq(s, expiryWords(p[0], NOON).startsWith(p[1]), true)
starts("a few hours out is today", [NOON + 3 * 3600e3, "expires today at"])
starts("overnight is tomorrow", [NOON + 20 * 3600e3, "expires tomorrow at"])
eq("within the week it names the weekday", /^expires \w+day at /.test(expiryWords(NOON + 3 * 86400e3, NOON)), true)
eq("and not today or tomorrow", /today|tomorrow/.test(expiryWords(NOON + 3 * 86400e3, NOON)), false)
eq("a link already gone says so", expiryWords(NOON - 1000, NOON), "expired")

// --- usage ------------------------------------------------------------------
// The arithmetic behind a page that claims to say what things cost. Every number
// here is one somebody could act on, and the failure mode is a plausible wrong
// total rather than a crash, so it is exactly the shape that needs pinning.
const tok = (o) => ({ priced: true, cost: 0, savings: 0, in: 0, w5: 0, w1: 0, r: 0, out: 0, n: 0, ...o })
const REPORT = {
  files: 2, scanned_at: 0, scanning: false, models: [],
  days: [
    { day: "2026-07-24", models: [
      tok({ model: "claude-opus-5", agent: "Claude", cost: 10, savings: 4, r: 1000, out: 10, n: 2 }),
      tok({ model: "gpt-5.5", agent: "Codex", priced: false, in: 500, n: 1 }),
    ] },
    { day: "2026-07-26", models: [
      tok({ model: "claude-opus-5", agent: "Claude", cost: 5, savings: 1, r: 500, out: 5, n: 1 }),
    ] },
  ],
}
const TODAY = new Date(2026, 6, 26)

// A window covers every day in it, including the ones nothing happened on: a
// chart that silently drops empty days compresses time and makes an idle week
// look as busy as a hard one.
eq("a window has one row per day", window_(REPORT, 7, TODAY).length, 7)
eq("and it ends on today", window_(REPORT, 7, TODAY)[6].day, "2026-07-26")
eq("an empty day is present but empty", window_(REPORT, 7, TODAY)[5].models.length, 0)
eq("a day outside the window is dropped", window_(REPORT, 1, TODAY).length, 1)
eq("...and it is today's", totals(window_(REPORT, 1, TODAY)).cost, 5)

const W = window_(REPORT, 7, TODAY)
eq("totals add across days", totals(W).cost, 15)
eq("responses add too", totals(W).n, 4)
eq("models roll up across days", byModel(W).map((m) => m.model), ["claude-opus-5", "gpt-5.5"])
eq("the biggest spender leads", byModel(W)[0].cost, 15)
eq("agents roll up by family", byAgent(W).map((a) => a.model), ["Claude", "Codex"])

// Unpriced is contagious: a bucket holding one unpriced model has a cost that is
// a floor, not a total, and rolling it up as priced would launder that.
eq("an unpriced model stays unpriced", byModel(W)[1].priced, false)
eq("and it makes its total a floor", totals(W).priced, false)
eq("a priced-only rollup stays priced", byAgent(W)[0].priced, true)

// The page states its own coverage rather than letting the headline imply it.
eq("priced share is by tokens", percent(pricedShare(W)), "75%")
eq("nothing measured is fully priced", pricedShare([]), 1)

eq("daily cost is per day, in order", dailyCost(W), [0, 0, 0, 0, 10, 0, 5])

// Money and counts both span several orders of magnitude on one page, so neither
// can use a fixed precision.
eq("thousands lose the cents", money(12500.95), "$12,501")
eq("dollars keep them", money(4.5), "$4.50")
eq("a fraction of a cent still shows", money(0.0031), "$0.0031")
eq("zero is plain", money(0), "$0")
eq("billions are readable", compact(10_600_000_000), "10.6B")
eq("so are millions", compact(130_000_000), "130M")
eq("and small counts are exact", compact(65_193), "65K")
eq("a tiny share does not round to nothing", percent(0.0004), "<0.1%")
// ...and neither end may round to a certainty it does not have. 99.93% shown as
// "100%" beside its own complement as "<0.1%" reads as a contradiction, and on
// the cost-quality panel it claims exactly the completeness being audited.
eq("an almost-whole share does not round to all", percent(0.9993), ">99.9%")
eq("a genuinely whole share is whole", percent(1), "100%")
// Exactly "0%", not "0.0%": the decimal implies a rounding that did not happen,
// and this panel's whole job is to be honest about what it could not price.
eq("and nothing is nothing", percent(0), "0%")

eq("total tokens count every tier", totalTokens(tok({ in: 1, w5: 2, w1: 3, r: 4, out: 5 })), 15)


// --- how many folders the sidebar shows -------------------------------------
// A quiet folder is one holding nothing but past work. Those are capped; a
// folder with something LIVE in it is never counted against the cap and never
// dropped, because hiding a running agent to make room for one somebody last
// opened on Tuesday is the wrong way round.
const grp = (label, kinds) => ({ key: label, label, named: false, items: kinds.map((k) => ({ kind: k })) })
const isLive = (r) => r.kind === 'live'
const quiet = (label) => grp(label, ['recent'])
const busy = (label) => grp(label, ['live'])

eq(
  'quiet folders are capped',
  visibleGroups([quiet('a'), quiet('b'), quiet('c'), quiet('d'), quiet('e')], isLive, 3).shown.map((g) => g.label),
  ['a', 'b', 'c'],
)
eq(
  'the cut folders are counted, so the link can say so',
  visibleGroups([quiet('a'), quiet('b'), quiet('c'), quiet('d'), quiet('e')], isLive, 3).hidden,
  2,
)
eq(
  'a live folder is never dropped, however far down it sits',
  visibleGroups([quiet('a'), quiet('b'), quiet('c'), quiet('d'), busy('live-one')], isLive, 3).shown.map((g) => g.label),
  ['a', 'b', 'c', 'live-one'],
)
eq(
  'live folders do not spend the quiet budget',
  visibleGroups([busy('L1'), busy('L2'), quiet('a'), quiet('b'), quiet('c'), quiet('d')], isLive, 3)
    .shown.map((g) => g.label),
  ['L1', 'L2', 'a', 'b', 'c'],
)
eq(
  'a folder holding one live session among past ones stays',
  visibleGroups([quiet('a'), quiet('b'), quiet('c'), grp('mixed', ['recent', 'live'])], isLive, 3)
    .shown.map((g) => g.label),
  ['a', 'b', 'c', 'mixed'],
)
eq('nothing hidden when the list is short', visibleGroups([quiet('a')], isLive, 3).hidden, 0)

// --- review deck --------------------------------------------------------------
// What lands publicly on somebody's pull request, under a shared bot identity.
// The rule that most needs pinning: an UNDECIDED finding is SENT. Silence is not
// a dismissal, and a reviewer that quietly dropped everything you had not got to
// would be worse than one that posted too much, because you would never learn
// what it had found.

const F = (index, severity, extra = {}) => ({
  index, severity, file: 'a.go', line: 1, side: 'RIGHT', title: 't', body: 'b',
  confidence: 'high', inline: true, ...extra,
})
const FS = [F(0, 'minor'), F(1, 'blocker'), F(2, 'major'), F(3, 'minor', { inline: false })]
const NONE = {}

eq('findings are ordered worst first', ordered(FS, NONE).map((f) => f.index), [1, 2, 0, 3])
// The sort is stable, so an overruled finding keeps its place among its new
// equals rather than going last.
eq(
  'an overruled severity moves the finding immediately',
  ordered(FS, { 1: { title: 't', body: 'b', severity: 'minor' } }).map((f) => f.index),
  [2, 0, 1, 3],
)

eq('nothing decided still sends everything', tally(FS, NONE, NONE).sending, 4)
eq('and counts none of it resolved', tally(FS, NONE, NONE).resolved, 0)
eq('accepting resolves without changing what is sent', tally(FS, { 0: 'accept' }, NONE).sending, 4)
eq('dismissing is the only thing that holds one back', tally(FS, { 1: 'dismiss' }, NONE).sending, 3)
eq('both count as resolved', tally(FS, { 0: 'accept', 1: 'dismiss' }, NONE).resolved, 2)
eq('undecided is what is left', tally(FS, { 0: 'accept' }, NONE).undecided, 3)

// The headline is counted at the EDITED severity, or overruling the only blocker
// still announces one.
eq('a dismissed blocker leaves the headline', tally(FS, { 1: 'dismiss' }, NONE).blockers, 0)
eq(
  'an overruled blocker leaves it too',
  tally(FS, NONE, { 1: { title: 't', body: 'b', severity: 'minor' } }).blockers,
  0,
)
// An accepted blocker is still a blocker: accepting means you will fix it, not
// that it stopped being one.
eq('an accepted blocker is still counted', tally(FS, { 1: 'accept' }, NONE).blockers, 1)
eq('an unknown severity still counts as something', tally([F(0, 'critical')], NONE, NONE).counts.minor, 1)

eq('the headline is a sentence', headline(tally(FS, NONE, NONE)), 'One thing should block this merge')
eq('and plural when it should be', headline(tally([F(0,'major'),F(1,'major')], NONE, NONE)), 'Two things worth fixing')
eq('nothing found says so', headline(tally([], NONE, NONE)), 'Nothing worth reporting')

eq('the send control says what it will send', sendLabel(tally(FS, NONE, NONE), false), 'Post 4 findings')
eq('one is not pluralised', sendLabel(tally([F(0,'minor')], NONE, NONE), false), 'Post 1 finding')
eq(
  'dismissing everything offers the summary',
  sendLabel(tally(FS, { 0: 'dismiss', 1: 'dismiss', 2: 'dismiss', 3: 'dismiss' }, NONE), false),
  'Post the summary',
)

// The queue's gutter must not reflow at ten.
eq('row numbers are padded', [pad(1), pad(9), pad(10)], ['01', '09', '10'])
// And the cursor cannot fall off either end.
eq('step clamps at the top', step(0, -1, 3), 0)
eq('step clamps at the bottom', step(2, 1, 3), 2)
eq('step on an empty deck is harmless', step(0, 1, 0), 0)

// --- prose ------------------------------------------------------------------
// A finding's argument is dense with the things a reader is hunting for, and
// rendering them flat throws away structure the sentence already has. These
// rules are guesses about how a model writes; over-matching is the failure that
// matters, because prose peppered with false code spans reads worse than prose
// with none.

const P = (s) => proseHtml(s)

eq('a camelCase identifier is code', P('advanceReview cannot tell'), '<code class="code">advanceReview</code> cannot tell')
eq('a dotted identifier is code', P('calls session.Close now'), 'calls <code class="code">session.Close</code> now')
eq(
  'a file and line is a location',
  P('(internal/session/answer.go:23)'),
  '(<code class="loc">internal/session/answer.go:23</code>)',
)
eq('a line range too', P('at shareupload.go:196-203 it'), 'at <code class="loc">shareupload.go:196-203</code> it')
eq('a call is code', P('does safeName(a.Name) first'), 'does <code class="code">safeName(a.Name)</code> first')
// Backticks are the model saying so, and must beat every heuristic.
eq('backticks win', P('sets `a plain phrase` here'), 'sets <code class="code">a plain phrase</code> here')
// The failure that matters: ordinary English must come through untouched.
eq(
  'plain prose is left alone',
  P('The file outlives the run and nobody deletes it.'),
  'The file outlives the run and nobody deletes it.',
)
eq('a sentence-initial capital is not an identifier', P('This is fine.'), 'This is fine.')
// Escaping happens on the way out, after tokenising the raw text: escaping first
// would run the patterns over &lt; and friends.
eq('html in prose is escaped', P('the <script> tag'), 'the &lt;script&gt; tag')
eq(
  'html inside a code span is escaped too',
  P('`<img onerror=x>`'),
  '<code class="code">&lt;img onerror=x&gt;</code>',
)
// A /g pattern carries lastIndex between calls, which silently skips matches in
// every run after the first.
eq(
  'every identifier in a sentence is marked, not just the first',
  P('buildContent calls safeName'),
  '<code class="code">buildContent</code> calls <code class="code">safeName</code>',
)

// --- the detail rail ----------------------------------------------------------
//
// Every panel answers from whatever the record holds, and none of them may
// report the absence of a FIELD as the absence of an ANSWER. That was a real
// bug and a loud one: the rail printed "no suggested change, nothing recorded
// about what checked it" onto a finding that had been independently verified,
// carried a thousand words of evidence, and had a confidence the rail showed
// nowhere at all.
{
  const F = (over = {}) => ({
    index: 0, file: 'a.go', line: 1, side: 'RIGHT', title: 't', body: 'b',
    severity: 'major', confidence: 'high', inline: true, ...over,
  })

  // The patch is the best rendering of a fix, and it wins when there is one.
  eq('a patch is the fix', fixOf(F({ patch: { title: 'x', lines: [{ sign: '+', text: 'a' }] } })).kind, 'patch')
  // But a suggestion the server could not turn into a diff is still a fix, and
  // showing nothing was throwing away the answer to the panel's own question.
  eq('a suggestion with no patch is still a fix', fixOf(F({ suggestion: 'do it this way' })).kind, 'text')
  eq('and it carries the text', fixOf(F({ suggestion: ' do it this way ' })).text, 'do it this way')
  // The margin the whole suggestion shares is spent on nothing in a 344px
  // column, and the relative indentation inside it has to survive exactly. The
  // same rule the server applies to a patch; see stripCommonIndent.
  eq(
    'the shared margin goes and the shape stays',
    fixOf(F({ suggestion: '\t\tif !ok {\n\t\t\treturn err\n\t\t}' })).text,
    'if !ok {\n\treturn err\n}',
  )
  eq(
    'mixed indentation is left alone rather than sliced',
    fixOf(F({ suggestion: '\tif ok {\n  deep()' })).text,
    '\tif ok {\n  deep()',
  )
  // An empty patch is not a patch: a diff with no lines renders as a frame
  // around nothing, which reads as a rendering fault.
  eq('an empty patch falls through', fixOf(F({ patch: { title: 'x', lines: [] }, suggestion: 's' })).kind, 'text')
  eq('nothing at all says so', fixOf(F()).kind, 'none')

  // What checked it is never empty, because two rows are always available.
  const rows = checkRows(F({ verified: true }))
  eq('verification is always reported', rows.some((r) => r.key === 'CHECKED'), true)
  eq(
    'and it says the refutation failed',
    rows.find((r) => r.key === 'CHECKED').value.includes('refute'),
    true,
  )
  eq('confidence has somewhere to be at last', rows.some((r) => r.key === 'CONFIDENCE'), true)
  // An unverified finding is not silently the same as a verified one.
  eq(
    'an unchecked claim says it is unchecked',
    checkRows(F()).find((r) => r.key === 'CHECKED').value.includes('not independently checked'),
    true,
  )
  // The reviewer's own grounds come first, and are uppercased for the label column.
  const withGrounds = checkRows(F({ grounds: [{ key: 'trace', value: 'a -> b' }] }))
  eq('grounds lead', withGrounds[0].key, 'TRACE')
  eq('and the standing rows follow', withGrounds.length, 3)
  // A row with nothing in it is not a row.
  eq('an empty ground is dropped', checkRows(F({ grounds: [{ key: 'TESTS', value: '' }] })).length, 2)
}

// A review that posts no findings is not the same as one that found nothing.
// Seen on a real run over 127 files: three candidates, all three refuted by the
// check, and a screen that said "Nothing worth reporting" -- which reads as "I
// looked and it is fine" when what happened was the opposite of that.
eq('nothing found says so', emptyHeadline(0), 'Nothing worth reporting')
eq('one refuted is not nothing', emptyHeadline(1), 'One thing was considered, and it did not hold up')
eq('three refuted is not nothing', emptyHeadline(3), 'Three things were considered, and none held up')
eq('and it counts past the words', emptyHeadline(12).startsWith('12 things'), true)

// --- agents -------------------------------------------------------------------
// The subagent strip. "Just finished" is when THIS device saw it finish, so a
// tick never flashes on a row that ended before anybody looked.
{
  const T = 1_000_000
  const run = (id, ms = 1000) => ({ id, title: id, elapsed_ms: ms, running: true })
  const done = (id, ms = 1000) => ({ id, title: id, elapsed_ms: ms, running: false, status: 'completed' })

  const live = mergeBoard([], [run('a'), run('b')], T, false)
  eq('agents: running rows are shown', visibleAgents(live, T).map((a) => a.id), ['a', 'b'])

  const finished = mergeBoard(live, [done('a'), run('b')], T + 500, false)
  eq('agents: one finishing stays a moment with its tick',
    visibleAgents(finished, T + 500 + DONE_LINGER_MS - 1).map((a) => a.id), ['a', 'b'])
  eq('agents: and then goes',
    visibleAgents(finished, T + 500 + DONE_LINGER_MS + 1).map((a) => a.id), ['b'])
  eq('agents: a later board does not restart its linger',
    mergeBoard(finished, [done('a'), run('b')], T + 3000, false)[0].doneAt, T + 500)

  const opened = mergeBoard([], [done('old'), run('b')], T, true)
  eq('agents: a hello never flashes something that finished before we looked',
    visibleAgents(opened, T).map((a) => a.id), ['b'])

  // Elapsed is the server's measurement plus only the time since receipt, so a
  // phone with a wrong clock still counts right; a finished one stops.
  eq('agents: elapsed counts on from receipt', elapsedMs(mergeBoard([], [run('a', 5000)], T, false)[0], T + 2000), 7000)
  eq('agents: a finished one is frozen', elapsedMs(finished[0], T + 60_000), 1000)
  eq('agents: clock under an hour', clock(72_000), '1:12')
  eq('agents: clock past an hour', clock(3_723_000), '1:02:03')
  eq('agents: label singular', agentsLabel(1), '1 agent')
  eq('agents: label plural', agentsLabel(3), '3 agents')

  // The pill's line, the desktop's words: agents and commands counted apart,
  // what is done said after what runs, "finished" once nothing runs.
  const ag = (running, kind = 'general-purpose') => ({ running, kind })
  const cmd = (running) => ({ running })
  eq('agents: agents working', agentSummary([ag(true), ag(true)]), '2 agents working')
  eq('agents: mixed is running', agentSummary([ag(true), cmd(true), cmd(false)]), '1 agent \u00b7 1 command running \u00b7 1 done')
  eq('agents: commands alone', agentSummary([cmd(true)]), '1 command running')
  eq('agents: all finished', agentSummary([ag(false), cmd(false)]), '1 agent \u00b7 1 command finished')
  eq('agents: the longest running clock', longestMs(mergeBoard([], [run('a', 5000), run('b', 9000), done('c', 99_000)], T, false), T), 9000)
  eq('agents: a kind in sentence case', [kindWord({ kind: 'general-purpose' }), kindWord({ kind: 'Explore' }), kindWord({})], ['General purpose agent', 'Explore agent', 'Command'])
  eq('agents: the cd boilerplate goes', activityLine({ activity: 'Running cd /home/me/kunai && go test ./...' }), 'Running go test ./...')
  eq('agents: an activity that is the title says nothing', activityLine({ activity: 'make', title: 'make' }), '')
  eq('agents: only the first line', activityLine({ activity: 'a\nb' }), 'a')
}

// --- long user messages fold ----------------------------------------------
{
  eq('fold: a short message stays whole', foldUser('hello'), null)
  eq('fold: twelve lines stay whole', foldUser(Array(FOLD_LINES).fill('x').join('\n')), null)
  const log = Array.from({ length: 312 }, (_, i) => `line ${i + 1}`).join('\n') + '\n'
  const f = foldUser(log)
  eq('fold: a long message says its size', f?.size, '312 lines')
  eq('fold: it shows its first ten lines', f?.preview.split('\n').length, 10)
  const one = 'y'.repeat(FOLD_CHARS + 1)
  eq('fold: one enormous line folds by characters', foldUser(one)?.size, `${FOLD_CHARS + 1} characters`)
  eq('fold: and is cut with an ellipsis', foldUser(one)?.preview.endsWith('\u2026'), true)
}

// --- sidebar tree (the desktop's sidebartree.rs rules) ----------------------
{
  const DAY = 86_400_000
  const NOW = 100 * DAY
  const item = (id, project, o = {}) => ({
    id, machineId: o.m ?? 'a', cwd: o.cwd ?? project, project, repo: '', workspace: o.ws,
    live: !!o.live, working: !!o.working, awaiting: !!o.awaiting, touched: o.touched ?? NOW,
  })
  const ids = (rows) => rows.map((r) =>
    r.node.kind === 'machine' ? `M:${r.node.label}`
    : r.node.kind === 'folder' ? `F:${r.node.folder.label}`
    : r.node.kind === 'more' ? `+${r.node.hidden}`
    : r.node.item.id)

  eq('tree: home is a container', isContainer('/home/me'), true)
  eq('tree: a mac home is a container', isContainer('/Users/me/'), true)
  eq('tree: /tmp and below are containers', [isContainer('/tmp'), isContainer('/tmp/x/y')], [true, true])
  eq('tree: a codebase under home is not', isContainer('/home/me/code'), false)
  eq('tree: no codebase is Other', isOther({ cwd: '/home/me' }), true)
  eq('tree: a named workspace is never Other', isOther({ cwd: '/home/me', workspace: 'Ops' }), false)
  eq('tree: a project in /tmp is Other', isOther({ cwd: '/tmp/x', project: '/tmp/x' }), true)

  // A folder shows its newest three, live ones always, then "N more". Even
  // one machine is a level of its own.
  const k = ['k1', 'k2', 'k3', 'k4', 'k5'].map((id) => item(id, '/c/kanji'))
  const live = item('live', '/c/kanji', { live: true, working: true })
  let t = sbTree([{ id: 'a', label: 'a', self: true, reach: 'online', laptop: false, items: [live, ...k] }], {}, NOW)
  eq('tree: one machine is still a level', ids(t), ['M:a', 'F:kanji', 'live', 'k1', 'k2', '+3'])
  eq('tree: guides run on to the last child only', [t[2].rails, t[5].rails], [[false, true], [false, false]])
  eq('tree: a folder with children says so', t[1].kids, true)
  eq('tree: a first child knows it', [t[1].first, t[2].first, t[3].first], [true, true, false])
  t = sbTree([{ id: 'a', label: 'a', self: true, reach: 'online', laptop: false, items: [live, ...k] }], {}, NOW, { showAll: new Set(['f:a/kanji']) })
  eq('tree: show all lists every one and offers fewer', ids(t).slice(-2), ['k5', '+0'])

  // A small machine (three sessions or fewer) opens everything, even history
  // from months ago.
  const old = (id) => item(id, '/c/old', { touched: NOW - 90 * DAY })
  eq('tree: a small machine opens every folder', ids(sbTree([{ id: 'a', label: 'a', self: true, reach: 'online', laptop: false, items: [old('o1'), old('o2')] }], {}, NOW)), ['M:a', 'F:old', 'o1', 'o2'])

  // Families: a delegated session sits one level in, under its parent, and the
  // family names its accounts.
  const parent = { ...item('p', '/c/kunai', { live: true, working: true }), id: 'p' }
  const kid = { ...item('c', '/c/kunai', { live: true, working: true }), id: 'c', parent: 'p' }
  const fam = sbTree([{ id: 'a', label: 'a', self: true, reach: 'online', laptop: false, items: [kid, parent] }], {}, NOW)
  eq('tree: a child sits under its parent', ids(fam), ['M:a', 'F:kunai', 'p', 'c'])
  eq('tree: one level further in', [fam[2].depth, fam[3].depth], [2, 3])
  eq('tree: a handoff names its accounts', [fam[2].node.handoff, fam[3].node.child], [true, true])

  // Folders by urgency: waiting, then working, then unread, then history;
  // then the most recently touched.
  const urg = sbTree([{ id: 'a', label: 'a', self: true, reach: 'online', laptop: false, items: [
    item('h', '/c/hist', { touched: NOW }),
    { ...item('u', '/c/unread', { live: true, touched: NOW - DAY }), unread: true },
    item('w', '/c/work', { live: true, working: true }),
    item('q', '/c/ask', { live: true, working: true, awaiting: true }),
  ] }], {}, NOW)
  eq('tree: folders by urgency', urg.filter((r) => r.node.kind === 'folder').map((r) => r.node.folder.label), ['ask', 'work', 'unread', 'hist'])

  // Machines: open when this one or holding live or unread work; a closed one
  // carries totals; an offline one never opens.
  const peer = (id, items, reach = 'online') => ({ id, label: id, self: false, reach, laptop: false, items })
  const fleet = sbTree([
    { id: 'me', label: 'me', self: true, reach: 'online', laptop: true, items: [] },
    peer('quiet', [item('x', '/c/x', { touched: NOW - 30 * DAY })]),
    peer('busy', [item('y', '/c/y', { live: true, working: true, awaiting: true })]),
    peer('gone', [item('z', '/c/z', { live: true, working: true })], 'offline'),
  ], {}, NOW)
  const mrow = (id) => fleet.find((r) => r.node.kind === 'machine' && r.node.id === id).node
  eq('tree: a quiet peer starts closed', mrow('quiet').open, false)
  eq('tree: a peer with work starts open', mrow('busy').open, true)
  eq('tree: an offline machine never opens', mrow('gone').open, false)
  eq('tree: a closed machine counts what it hides', mrow('gone').rollup, { ask: 0, run: 1, unread: 0 })
  eq('tree: an offline machine stays shut even opened by hand', sbTree([peer('gone', [item('z', '/c/z')], 'offline')], { 'm:gone': true }, NOW).length, 1)

  // A branch shared by every live session is said on the folder; several are
  // said under each title.
  const one = buildFolders('a', [{ ...item('b1', '/c/k', { live: true }), branch: 'feat/x' }, { ...item('b2', '/c/k', { live: true }), branch: 'feat/x' }])[0]
  const many = buildFolders('a', [{ ...item('b1', '/c/k', { live: true }), branch: 'feat/x' }, { ...item('b2', '/c/k', { live: true }), branch: 'feat/y' }])[0]
  const dflt = buildFolders('a', [{ ...item('b1', '/c/k', { live: true }), branch: 'main' }])[0]
  eq('tree: one branch is said on the folder', [one.branch, one.multiBranch], ['feat/x', false])
  eq('tree: several are said per row', [many.branch, many.multiBranch], [undefined, true])
  eq('tree: the default branch is never said', dflt.branch, undefined)

  // View all opens everything; ending it with a fold keeps the rest open.
  const va = sbTree([peer('quiet', [item('x', '/c/x', { touched: NOW - 30 * DAY })])], {}, NOW, { expandAll: true })
  eq('tree: view all opens a quiet machine', ids(va), ['M:quiet', 'F:x', 'x'])
  const kept = openKeys(va)
  eq('tree: what view all opened can be kept', ids(sbTree([peer('quiet', [item('x', '/c/x', { touched: NOW - 30 * DAY })])], {}, NOW, { keptOpen: kept })), ['M:quiet', 'F:x', 'x'])

  // Fold defaults: working always open, else open only if touched this week;
  // a hand override wins except over a session at work.
  const [stale] = buildFolders('a', [item('s', '/c/old', { touched: NOW - 8 * DAY })])
  const [fresh] = buildFolders('a', [item('r', '/c/new', { touched: NOW - 2 * DAY })])
  const [busy] = buildFolders('a', [item('w', '/c/busy', { live: true, awaiting: true, working: true, touched: NOW - 30 * DAY })])
  eq('tree: a stale folder starts closed', folderOpen(stale, {}, NOW), false)
  eq('tree: a recent folder starts open', folderOpen(fresh, {}, NOW), true)
  eq('tree: opened by hand stays open', folderOpen(stale, { [stale.key]: true }, NOW), true)
  eq('tree: closed by hand stays closed', folderOpen(fresh, { [fresh.key]: false }, NOW), false)
  eq('tree: a session that needs you never hides', folderOpen(busy, { [busy.key]: false }, NOW), true)

  // Home and /tmp sessions go under Other, and Other sits last.
  const fs = buildFolders('a', [item('h', '', { cwd: '/home/me' }), item('p', '/c/pattaya')])
  eq('tree: Other sits last', fs.map((f) => f.label), ['pattaya', OTHER])

  // Machines: this one, then online, then checking, then offline last.
  const ms = inMachineOrder([
    { label: 'off', self: false, reach: 'offline' },
    { label: 'chk', self: false, reach: 'checking' },
    { label: 'on', self: false, reach: 'online' },
    { label: 'me', self: true, reach: 'online' },
  ], (m) => m)
  eq('tree: machines in reach order', ms.map((m) => m.label), ['me', 'on', 'chk', 'off'])
  const two = sbTree([
    { id: 'b', label: 'ubuntu', self: false, reach: 'offline', laptop: false, items: [] },
    { id: 'a', label: 'mac', self: true, reach: 'online', laptop: true, items: [item('x', '/c/k'), item('y', '/c/j')] },
  ], {}, NOW)
  eq('tree: a fleet nests folders under machines', ids(two), ['M:mac', 'F:j', 'y', 'F:k', 'x', 'M:ubuntu'])
  eq("tree: the machine's guide runs past j's last child", two[2].rails, [true, false])
  eq('tree: an offline machine has nothing under it', [two[5].node.empty, two[5].kids], [true, false])
  eq('tree: a folded machine hides its folders', ids(sbTree([
    { id: 'a', label: 'mac', self: true, reach: 'online', laptop: true, items: [item('x', '/c/k')] },
    { id: 'b', label: 'b', self: false, reach: 'online', laptop: false, items: [] },
  ], { 'm:a': false }, NOW)), ['M:mac', 'M:b'])
  eq('tree: search opens everything', ids(sbTree([{ id: 'a', label: 'a', self: true, reach: 'online', laptop: false, items: k.map((x) => ({ ...x, touched: 0 })) }], {}, NOW, { expandAll: true })), ['M:a', 'F:kanji', 'k1', 'k2', 'k3', 'k4', 'k5'])
  eq('tree: a MacBook is a laptop', [looksLikeLaptop('subrahmanyas-MacBook-Pro'), looksLikeLaptop('linux')], [true, false])
  eq('tree: three show', FOLDER_SHOWS, 3)
}

// --- settings tree (the desktop's settings/tree.rs) ------------------------
{
  const ms = [
    { id: 'u', label: 'ubuntu', self: false, reach: 'offline', laptop: false },
    { id: 'l', label: 'linux', self: true, reach: 'online', laptop: false },
    { id: 'm', label: 'mac', self: false, reach: 'online', laptop: true },
  ]
  const ids = (rows) => rows.map((r) => r.node.kind === 'app' ? 'App' : r.node.kind === 'machine' ? `M:${r.node.m.id}${r.node.open ? '+' : ''}` : r.node.section)
  const t = settingsRows(ms, 'l', {})
  eq('settings: App first, then this machine open, others folded and in reach order',
    ids(t), ['App', ...APP_PAGES, 'M:l+', ...MACHINE_PAGES, 'M:m', 'M:u'])
  eq('settings: the last page ends its guide', t[APP_PAGES.length].rails, [false])
  eq('settings: another machine current opens it', ids(settingsRows(ms, 'm', {})).filter((x) => x.startsWith('M:')), ['M:l', 'M:m+', 'M:u'])
  eq('settings: a machine opened by hand stays open', ids(settingsRows(ms, 'l', { u: true })).filter((x) => x.startsWith('M:')), ['M:l+', 'M:m', 'M:u+'])
  eq('settings: this machine is This computer', machineName({ label: 'linux', self: true }), { name: 'This computer', host: 'linux' })
  eq('settings: another keeps its name', machineName({ label: 'mac', self: false }), { name: 'mac', host: '' })
}

// --- an agent's trace, summary first (the desktop's tracesum.rs) ------------
{
  const blocks = [
    { type: 'tool_use', id: 'a', name: 'Read', input: { file_path: '/r/internal/session/ring.go' } },
    { type: 'text', text: 'Now the test.' },
    { type: 'tool_use', id: 'b', name: 'Edit', input: { file_path: '/r/internal/session/ring.go' } },
    { type: 'tool_use', id: 'c', name: 'Write', input: { file_path: '/r/internal/session/ring_test.go' } },
    { type: 'tool_use', id: 'd', name: 'Bash', input: { command: 'cd /r && go test ./internal/session/' } },
    { type: 'tool_use', id: 'e', name: 'Bash', input: { command: 'GOFLAGS=-count=1 go vet ./...' } },
    { type: 'tool_use', id: 'f', name: 'Bash', input: { command: 'git diff --stat' } },
  ]
  const done = (id) => (id === 'f' ? null : { failed: id === 'e' })
  const s = traceSummary(blocks, done)
  eq('trace: steps and commands counted', [s.steps, s.commands], [6, 3])
  eq('trace: changed once each, a new file marked', s.changed.map((f) => [f.name, f.fresh]), [['ring.go', false], ['ring_test.go', true]])
  eq('trace: read', s.read.map((f) => f.dir), ['internal/session'])
  eq('trace: ran grouped by program, most used first', s.ran, [['go', 2], ['git', 1]])
  eq('trace: now is the step still running', s.now, 6)
  eq('trace: a failed step says so', s.lines.find((l) => l.index === 5).failed, true)
  eq('trace: prose kept between steps', s.lines[1], { kind: 'prose', index: 1, text: 'Now the test.' })
  eq('trace: cd and env do not name the program', [programOf('cd "a b" && npm test'), programOf('FOO=1 ./bin/kunai -x')], ['npm', 'kunai'])
  eq('trace: latest keeps the last few', traceLatest(s.lines, 3).map((l) => l.index), [4, 5, 6])
}

// --- long pastes become chips (the desktop's paste.rs) ----------------------
{
  const log = Array.from({ length: 312 }, (_, i) => `line ${i}`).join('\n') + '\n'
  eq('paste: twenty lines stay text', isLongPaste(Array(20).fill('x').join('\n')), false)
  eq('paste: a log becomes a chip', isLongPaste(log), true)
  eq('paste: one enormous line too', isLongPaste('y'.repeat(2001)), true)
  eq('paste: says its size', pasteSize(makePaste(1, log)), '312 lines')
  eq('paste: or its characters', pasteSize(makePaste(2, 'y'.repeat(2500))), '2500 characters')
  eq('paste: sent after the words, fenced', assemblePaste(' why? ', [makePaste(1, 'a\nb\n')]), 'why?\n\nPasted text:\n```\na\nb\n```')
  const sent = assemblePaste('look', [makePaste(1, 'a\nb'), makePaste(2, 'x ``` y')])
  eq('paste: read back as the words and each paste', [splitPastes(sent).typed, splitPastes(sent).pastes.map((p) => p.text)], ['look', ['a\nb', 'x ``` y']])
  eq('paste: a message without one comes back whole', splitPastes('Pasted text: no fence').pastes.length, 0)
  eq('paste: a paste alone', splitPastes(assemblePaste('', [makePaste(1, 'q')])).typed, '')
  eq('paste: a fence longer than any inside', assemblePaste('', [makePaste(1, 'x ```` y')]).split('\n')[1], '`````')
}

// --- theme -----------------------------------------------------------------
{
  // Light is the default: nothing stored, or anything unrecognised, is light.
  eq('theme: nothing stored is light', parseChoice(null), 'light')
  eq('theme: garbage is light', parseChoice('purple'), 'light')
  eq('theme: dark is kept', parseChoice('dark'), 'dark')
  eq('theme: system is kept', parseChoice('system'), 'system')
  eq('theme: system on a dark device', resolveTheme('system', true), 'dark')
  eq('theme: system on a light device', resolveTheme('system', false), 'light')
  eq('theme: an explicit light ignores the device', resolveTheme('light', true), 'light')
  eq('theme: the reveal covers the farthest corner', coverRadius(0, 0, 3, 4), 5)
  eq('theme: from the middle', coverRadius(50, 50, 100, 100), Math.hypot(50, 50))
  eq('theme: status bar follows the light canvas', themeColorFor({ nightly: false, fullView: false, theme: 'light' }), '#faf9f6')
  eq('theme: and the black one', themeColorFor({ nightly: false, fullView: false, theme: 'dark' }), '#000000')
  eq('theme: nightly header tints only behind the sidebar', themeColorFor({ nightly: true, fullView: true, theme: 'dark' }), '#000000')
}

console.log(`${pass}/${pass + fails.length} passed`)
for (const f of fails) console.log(`FAIL ${f}`)
process.exit(fails.length ? 1 : 0)
