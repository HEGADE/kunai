<script lang="ts">
  import type { ChatConnection } from '../lib/chat.svelte'
  import { AGENT_ROWS, clock, elapsedMs, visibleAgents } from '../lib/agents'

  // The subagents at work, sitting on the composer the way the queue does.
  //
  // Here rather than in the conversation because this is where the eye already
  // is while waiting, it does not move when a reply scrolls, and it is the same
  // place whether an agent runs inside the turn or in the background after it
  // has ended -- which is the case that was invisible before: the reply had
  // finished, the session looked idle, and an agent was still working.
  //
  // Not numbered, unlike the queue below it. The queue's order is real (those
  // prompts run one after another); agents run at the same time, and a number
  // would claim a sequence that does not exist.
  //
  // Each row answers three things in reading order: what the agent was asked,
  // what it is doing right now (in the CLI's own words, nothing inferred), and
  // how much it has done (tool calls, elapsed) in mono, as data. A finished row
  // stays a few seconds with a tick, so three becoming two reads as one
  // finishing rather than one vanishing.
  let { chat, shown = $bindable(false) }: { chat: ChatConnection; shown?: boolean } = $props()

  let now = $state(Date.now())
  let expanded = $state(false)

  const rows = $derived(visibleAgents(chat.agents, now))
  const running = $derived(rows.filter((a) => a.running).length)
  const extra = $derived(Math.max(0, rows.length - AGENT_ROWS))
  const listed = $derived(expanded ? rows : rows.slice(0, AGENT_ROWS))

  $effect(() => {
    shown = rows.length > 0
  })

  // A clock only while there is something to count or to let linger, so an
  // idle composer runs no timer at all.
  $effect(() => {
    if (!chat.agents.some((a) => a.running || (a.doneAt ?? 0) > 0)) return
    const t = setInterval(() => (now = Date.now()), 1000)
    return () => clearInterval(t)
  })

  // Collapse again once the board is short enough not to need it.
  $effect(() => {
    if (extra === 0) expanded = false
  })
</script>

{#if rows.length}
  <div class="agents" aria-label="{running} {running === 1 ? 'agent' : 'agents'} working">
    {#each listed as a (a.id)}
      <div class="row" class:done={!a.running} style:--depth={Math.max(0, (a.depth ?? 1) - 1)}>
        <span class="mark" aria-hidden="true">
          {#if a.running}
            <svg class="spin" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><path d="M12 3a9 9 0 1 1-9 9" /></svg>
          {:else}
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.5l4.5 4.5L19 7.5" /></svg>
          {/if}
        </span>
        <span class="what">
          <span class="title">{a.title || 'Agent'}</span>
          {#if a.running && a.activity}
            <span class="now">{a.activity}</span>
          {/if}
        </span>
        {#if a.background}
          <span class="tag" title="Keeps working after the reply ends">background</span>
        {/if}
        <span class="stats mono">
          {#if a.tools}<span class="tools">{a.tools} {a.tools === 1 ? 'tool' : 'tools'}</span>{/if}
          <span class="time">{clock(elapsedMs(a, now))}</span>
        </span>
      </div>
    {/each}
    {#if extra > 0}
      <button class="more" onclick={() => (expanded = !expanded)}>
        {expanded ? 'Show fewer' : `+${extra} more`}
      </button>
    {/if}
  </div>
{/if}

<style>
  /* Part of the composer, drawn as part of it: the same surface the queue uses
     (Queued.svelte), carrying the top arc, with the queue and the field below
     squaring their corners so the three read as one object. */
  .agents {
    max-width: 720px;
    margin: 0 auto;
    width: 100%;
    display: flex;
    flex-direction: column;
    background: var(--bg-raised);
    border: 1px solid var(--border-2);
    border-bottom: none;
    border-radius: 20px 20px 0 0;
    overflow: hidden;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 16px 8px calc(16px + var(--depth) * 18px);
    font-size: 12.5px;
    color: var(--text-2);
    transition: opacity 0.4s ease;
  }
  .row + .row,
  .row + .more {
    border-top: 1px solid var(--border);
  }
  /* Finished recedes a step: it is still there to say "this one is done", and
     no longer competes with what is still working. */
  .row.done {
    color: var(--text-4);
  }
  .mark {
    flex: none;
    display: flex;
    width: 13px;
    height: 13px;
    color: var(--text-3);
  }
  .mark svg {
    width: 13px;
    height: 13px;
  }
  .spin {
    animation: spin 0.9s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .what {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: baseline;
    gap: 10px;
    overflow: hidden;
  }
  .title {
    flex: none;
    max-width: 55%;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .now {
    flex: 1;
    min-width: 0;
    font-size: 12px;
    color: var(--text-4);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .tag {
    flex: none;
    font-size: 9.5px;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--text-4);
  }
  .stats {
    flex: none;
    display: flex;
    gap: 12px;
    font-size: 11px;
    color: var(--text-4);
  }
  .time {
    min-width: 30px;
    text-align: right;
  }
  .more {
    padding: 7px 16px;
    text-align: left;
    font-size: 11.5px;
    color: var(--text-4);
    background: none;
  }
  .more:hover {
    color: var(--text-2);
  }
  /* A phone has room for what it was asked or what it is doing, not both on
     one line, and the second is the one that changes: it goes underneath. */
  @media (max-width: 560px) {
    .what {
      flex-direction: column;
      gap: 1px;
    }
    .title {
      max-width: 100%;
    }
    .now {
      width: 100%;
    }
    .tools {
      display: none;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .spin {
      animation: none;
    }
  }
</style>
