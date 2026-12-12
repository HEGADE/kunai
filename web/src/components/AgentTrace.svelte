<script lang="ts">
  // What a subagent actually did, threaded under its Agent tool card. The CLI
  // streams a subagent's whole inner life tagged with the Agent call that spawned
  // it, so this is real activity, not a reconstruction: before it was read, that
  // work was rendered as the MAIN agent's own tool calls and text.
  //
  // Deliberately a compact trace, not a full nested chat: a subagent can run a
  // dozen tools, and at that size each one needs to read as a line you can scan.
  // Tool inputs stay collapsed behind the line; the agent's own words render as
  // quiet prose, because they are the answer it hands back.
  //
  // Summary first (the desktop app's agent panel): what it is doing NOW, the
  // numbers, what it CHANGED, READ and RAN, then its LATEST STEPS with what it
  // said between them, and "Show all" for the rest in place. The summarising
  // is lib/traceSum.ts.
  import ToolIcon from './tools/ToolIcon.svelte'
  import { describe } from '../lib/toolMeta'
  import { summarize, latest, type Line } from '../lib/traceSum'
  import Markdown from './Markdown.svelte'
  import type { Block, ToolResult } from '../lib/types'

  let {
    blocks,
    streaming = '',
    results = {},
  }: { blocks: Block[]; streaming?: string; results?: Record<string, ToolResult> } = $props()

  const LATEST = 7
  const sum = $derived(summarize(blocks, (id) => (results[id] ? { failed: results[id].isError } : null)))
  let all = $state(false)
  const lines = $derived<Line[]>(all ? sum.lines : latest(sum.lines, LATEST))
  // The summary earns its space once there is something to summarise; a
  // two-step agent reads fine as its two steps.
  const rich = $derived(sum.steps >= 3 || sum.changed.length > 0)
  const nowBlock = $derived(sum.now !== null ? blocks[sum.now] : null)
  const plural = (n: number, w: string) => `${n} ${w}${n === 1 ? '' : 's'}`
</script>

{#snippet step(b: Block, line: Line)}
  {@const label = describe(b.name ?? '', b.input)}
  <div class="row">
    <span class="ic"><ToolIcon name={b.name ?? ''} size={11} /></span>
    <span class="act">{label.action}</span>
    {#if label.file}<span class="f mono">{label.file}</span>{/if}
    {#if label.text}<span class="t" class:mono={label.mono}>{label.text}</span>{/if}
    <span class="sp"></span>
    {#if line.kind === 'step' && line.failed}
      <span class="err" title="This step reported an error">failed</span>
    {:else if line.kind === 'step' && line.running}
      <span class="spin" aria-label="Running"></span>
    {/if}
  </div>
{/snippet}

{#if blocks.length || streaming}
  <div class="trace">
    {#if rich}
      {#if nowBlock}
        {@const label = describe(nowBlock.name ?? '', nowBlock.input)}
        <div class="now">
          <span class="lbl">Now</span>
          <span class="spin" aria-hidden="true"></span>
          <span class="nowt">{label.action}{label.file ? ` ${label.file}` : ''}{label.text ? ` ${label.text}` : ''}</span>
        </div>
      {/if}
      <div class="tiles mono">
        <span>{plural(sum.steps, 'step')}</span>
        {#if sum.changed.length}<span>{sum.changed.length} changed</span>{/if}
        {#if sum.read.length}<span>{sum.read.length} read</span>{/if}
        {#if sum.commands}<span>{plural(sum.commands, 'command')}</span>{/if}
      </div>
      {#if sum.changed.length}
        <div class="sec"><span class="lbl">Changed</span>
          {#each sum.changed as f (f.path)}
            <span class="chip" title={f.path}><b class="mono">{f.fresh ? '+' : '~'}</b> {f.name}{#if f.dir}<i>{f.dir}</i>{/if}</span>
          {/each}
        </div>
      {/if}
      {#if sum.read.length}
        <div class="sec"><span class="lbl">Read</span>
          {#each sum.read.slice(0, 6) as f (f.path)}
            <span class="chip" title={f.path}>{f.name}{#if f.dir}<i>{f.dir}</i>{/if}</span>
          {/each}
          {#if sum.read.length > 6}<span class="more">+{sum.read.length - 6}</span>{/if}
        </div>
      {/if}
      {#if sum.ran.length}
        <div class="sec"><span class="lbl">Ran</span>
          {#each sum.ran as [prog, n] (prog)}
            <span class="chip mono">{prog}{#if n > 1}<i>×{n}</i>{/if}</span>
          {/each}
        </div>
      {/if}
      <div class="sec head">
        <span class="lbl">{all ? 'All steps' : 'Latest steps'}</span>
        {#if sum.lines.length > LATEST}
          <button class="showall" onclick={() => (all = !all)}>{all ? 'Show fewer' : `Show all ${sum.lines.length}`}</button>
        {/if}
      </div>
    {/if}
    {#each lines as line (line.index)}
      {#if line.kind === 'step'}
        {@render step(blocks[line.index], line)}
      {:else}
        <div class="says"><Markdown text={line.text} /></div>
      {/if}
    {/each}
    {#if streaming}
      <p class="says live">{streaming}</p>
    {/if}
  </div>
{/if}

<style>
  /* A hairline rail on the left says "this happened inside the agent above"
     without drawing a box around it (the tool card is already the box). */
  .trace {
    margin: 6px 0 2px;
    padding-left: 10px;
    border-left: 1px solid var(--border-2);
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    font-size: 11.5px;
    color: var(--text-3);
  }
  .ic {
    flex: none;
    display: flex;
    color: var(--text-4);
  }
  .act {
    flex: none;
    color: var(--text-2);
    font-weight: 500;
  }
  .f,
  .t {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .mono {
    font-family: var(--mono);
    font-size: 11px;
  }
  .sp {
    flex: 1;
  }
  .err {
    flex: none;
    font-size: 10.5px;
    color: var(--alert);
  }
  .spin {
    flex: none;
    width: 9px;
    height: 9px;
    border: 1.5px solid var(--border-2);
    border-top-color: var(--text-3);
    border-radius: 50%;
    animation: sp 0.7s linear infinite;
  }
  @keyframes sp {
    to {
      transform: rotate(360deg);
    }
  }
  /* The agent's own words: the answer it reports back, quieter than the main
     conversation because it is a step inside one turn, not a reply to you. */
  .says {
    margin: 2px 0;
    font-size: 12px;
    line-height: 1.5;
    color: var(--text-3);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .says.live {
    color: var(--text-4);
  }
  .lbl {
    flex: none;
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--text-4);
  }
  .now {
    display: flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
    font-size: 12px;
    color: var(--text-2);
  }
  .now .spin {
    border-top-color: var(--run);
  }
  .nowt {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tiles {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 12px;
    font-size: 11px;
    color: var(--text-3);
    margin-bottom: 2px;
  }
  .sec {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 6px;
    margin-top: 2px;
  }
  .sec.head {
    margin-top: 6px;
  }
  .chip {
    display: inline-flex;
    align-items: baseline;
    gap: 4px;
    max-width: 100%;
    padding: 1px 7px;
    border-radius: 6px;
    background: var(--panel-2);
    font-size: 11px;
    color: var(--text-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .chip b {
    font-weight: 600;
    color: var(--text-3);
  }
  .chip i {
    font-style: normal;
    color: var(--text-4);
  }
  .more {
    font-size: 11px;
    color: var(--text-4);
  }
  .showall {
    font-size: 11px;
    color: var(--text-3);
    padding: 2px 6px;
    border-radius: 6px;
  }
  .showall:hover {
    background: var(--panel-2);
    color: var(--text);
  }
</style>
