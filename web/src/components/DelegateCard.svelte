<script lang="ts">
  // A delegate call: this session handed a task to another account or
  // provider, which runs it as a session of its own.
  //
  // Promoted into the reply (lib/turns.ts) the way a chart is, because a
  // delegation can run for minutes and is the one thing in the turn somebody
  // wants to open: behind a "4 tool calls" disclosure it would be invisible
  // for exactly as long as it matters. It says where the task went and how it
  // is going, links to the child session, and keeps the task and the reply a
  // click away rather than printing both into the conversation a second time
  // (the model quotes what it needs).
  import { getContext, onDestroy } from 'svelte'
  import type { ToolResult } from '../lib/types'
  import {
    DELEGATES,
    delegateInput,
    delegateTarget,
    delegateView,
    type DelegateResolver,
  } from '../lib/delegate'
  import { clock } from '../lib/agents'
  import { markFor } from '../lib/providerMarks'
  import Markdown from './Markdown.svelte'

  let { id, input, result }: { id: string; input: unknown; result?: ToolResult } = $props()

  const resolver = getContext<DelegateResolver | undefined>(DELEGATES)
  const args = $derived(delegateInput(input))
  const child = $derived(id && resolver ? resolver.find(id) : undefined)
  const view = $derived(delegateView(result, child?.tag))
  const target = $derived(delegateTarget(args, child?.tag))
  const mark = $derived(markFor(child?.tag.account || args.account))
  const branch = $derived(child?.tag.branch ?? '')

  // A clock that ticks only while the child works.
  let now = $state(Date.now())
  const timer = setInterval(() => {
    if (view.phase === 'working') now = Date.now()
  }, 1000)
  onDestroy(() => clearInterval(timer))
  const elapsed = $derived(view.phase === 'working' && child?.since ? clock(Math.max(0, now - child.since)) : '')

  let open = $state<'' | 'task' | 'reply'>('')
  const toggle = (k: 'task' | 'reply') => (open = open === k ? '' : k)
</script>

<div class="dcard" class:working={view.phase === 'working' || view.phase === 'starting'} class:bad={view.phase === 'failed' || view.phase === 'refused' || view.phase === 'stopped'}>
  <div class="row">
    <svg class="mark" width="14" height="14" viewBox="0 0 24 24" aria-hidden="true"><path d={mark.d} style="fill:{mark.color}" /></svg>
    <span class="line">
      <span class="lead">Delegated to</span>
      <span class="target mono">{target}</span>
      <span class="dot" aria-hidden="true">·</span>
      <span class="status">{view.status}{#if elapsed}&nbsp;<span class="mono">{elapsed}</span>{/if}</span>
      {#if view.costUsd}<span class="dot" aria-hidden="true">·</span><span class="mono cost">${view.costUsd.toFixed(2)}</span>{/if}
    </span>
    <span class="sp"></span>
    {#if view.phase === 'working' || view.phase === 'starting'}<span class="spin" aria-label="Working"></span>{/if}
    {#if child && resolver}
      <button type="button" class="open" onclick={() => resolver.open(child)}>
        Open
        <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M7 17L17 7M9 7h8v8" /></svg>
      </button>
    {/if}
  </div>
  <div class="meta">
    <span class="mode mono">{args.mode === 'edit' ? 'edit' : 'read only'}</span>
    {#if branch}<span class="mono branch">{branch}</span>{/if}
    {#if view.reason}<span class="reason">{view.reason}</span>{/if}
    <span class="sp"></span>
    {#if args.task}<button type="button" class="disc" class:on={open === 'task'} aria-expanded={open === 'task'} onclick={() => toggle('task')}>Task</button>{/if}
    {#if view.reply}<button type="button" class="disc" class:on={open === 'reply'} aria-expanded={open === 'reply'} onclick={() => toggle('reply')}>Reply</button>{/if}
  </div>
  {#if open === 'task'}
    <div class="body task">{args.task}</div>
  {:else if open === 'reply'}
    <div class="body"><Markdown text={view.reply} /></div>
  {/if}
</div>

<style>
  .dcard {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px 12px;
    background: var(--panel);
    border: 1px solid var(--border);
    border-left: 2px solid var(--border-2);
    border-radius: var(--r-sm);
    max-width: 720px;
  }
  .dcard.working {
    border-left-color: var(--busy);
  }
  .dcard.bad {
    border-left-color: var(--alert);
  }
  .row,
  .meta {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .mark {
    flex: none;
  }
  .line {
    display: flex;
    align-items: baseline;
    gap: 6px;
    min-width: 0;
    flex-wrap: wrap;
    font-size: 13px;
  }
  .lead {
    color: var(--text-3);
  }
  .target {
    color: var(--text);
    font-size: 12.5px;
  }
  .dot {
    color: var(--text-4);
  }
  .status {
    color: var(--text-2);
  }
  .status .mono,
  .cost {
    font-size: 12px;
    color: var(--text-3);
  }
  .sp {
    flex: 1;
  }
  .meta {
    font-size: 11.5px;
    color: var(--text-4);
    padding-left: 22px;
  }
  .branch {
    color: var(--text-3);
  }
  .reason {
    color: var(--text-3);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }
  .open,
  .disc {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font: inherit;
    font-size: 12px;
    color: var(--text-3);
    background: none;
    border: 1px solid transparent;
    border-radius: var(--r-sm);
    padding: 2px 7px;
    cursor: pointer;
  }
  .open {
    border-color: var(--border);
    color: var(--text-2);
  }
  .open:hover,
  .disc:hover,
  .disc.on {
    background: var(--panel-2, var(--border));
    color: var(--text);
  }
  .body {
    margin-left: 22px;
    padding: 8px 10px;
    border-left: 1px solid var(--border-2);
    font-size: 13px;
    max-height: 420px;
    overflow: auto;
  }
  .task {
    white-space: pre-wrap;
    color: var(--text-2);
  }
  .spin {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    border: 1.5px solid var(--border-2);
    border-top-color: var(--text-2);
    animation: spin 0.9s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .spin {
      animation: none;
    }
  }
</style>
