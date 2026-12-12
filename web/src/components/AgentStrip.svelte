<script lang="ts">
  import type { ChatConnection } from '../lib/chat.svelte'
  import { activityLine, clock, elapsedMs, isCommand, kindWord, longestMs, summary, visibleAgents } from '../lib/agents'

  // The subagents and background commands at work, as the desktop shows them:
  // one quiet pill on the composer's edge, a stack of circles (numbered for an
  // agent, a terminal glyph for a command) beside one line saying what is going
  // on and the longest clock. Tapping it opens the list, summary first.
  //
  // Here rather than in the conversation because this is where the eye already
  // is while waiting, it does not move when a reply scrolls, and it is the same
  // place whether an agent runs inside the turn or in the background after it
  // has ended -- the case that was invisible before: the reply had finished,
  // the session looked idle, and an agent was still working.
  //
  // It used to be a stacked panel of full-width rows, one per task, each with
  // its raw activity line and an uppercase tag: on a phone it took a third of
  // the screen to say what one line can. The rows are still there, one tap
  // away, and say what each is doing only when that says something.
  //
  // The board is built from the CLI's task frames and nothing else, and a
  // finished row lingers only when this device saw it finish (lib/agents.ts).
  let { chat, shown = $bindable(false) }: { chat: ChatConnection; shown?: boolean } = $props()

  let now = $state(Date.now())
  let open = $state(false)

  const rows = $derived(visibleAgents(chat.agents, now))
  const running = $derived(rows.filter((a) => a.running).length)
  const said = $derived(summary(rows))
  const longest = $derived(clock(longestMs(rows, now)))
  // Circles at rest before the rest gather into "+N".
  const REST_MAX = 4
  const numbered = $derived.by(() => {
    let na = 0
    return rows.map((a) => ({ a, n: isCommand(a) ? 0 : ++na }))
  })
  const stack = $derived(numbered.slice(0, numbered.length > REST_MAX ? REST_MAX : numbered.length))
  const extra = $derived(Math.max(0, rows.length - REST_MAX))

  // The pill is its own row above the composer, not a cap on the field, so
  // the field keeps its own corners.
  $effect(() => {
    shown = false
  })

  // A clock only while there is something to count or to let linger, so an
  // idle composer runs no timer at all.
  $effect(() => {
    if (!chat.agents.some((a) => a.running || (a.doneAt ?? 0) > 0)) return
    const t = setInterval(() => (now = Date.now()), 1000)
    return () => clearInterval(t)
  })

  // Nothing left to list closes the list.
  $effect(() => {
    if (!rows.length) open = false
  })
</script>

<svelte:window onkeydown={(e) => open && e.key === 'Escape' && (open = false)} />

{#snippet circle(a: { running: boolean; kind?: string }, n: number)}
  <span class="dot" class:run={a.running} aria-hidden="true">
    {#if isCommand(a)}
      <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 8l4 4-4 4M12 17h7" /></svg>
    {:else}{n}{/if}
  </span>
{/snippet}

{#if rows.length}
  <div class="agents">
    <button
      class="pill"
      class:on={open}
      onclick={() => (open = !open)}
      aria-expanded={open}
      aria-label="{said}, {longest}. {open ? 'Hide' : 'Show'} the list"
    >
      <span class="stack">
        {#each stack as s (s.a.id)}{@render circle(s.a, s.n)}{/each}
        {#if extra > 0}<span class="dot more" aria-hidden="true">+{extra}</span>{/if}
      </span>
      <span class="said">{said}</span>
      <span class="clk mono">{longest}</span>
    </button>

    {#if open}
      <button class="scrim" onclick={() => (open = false)} aria-label="Close"></button>
      <div class="panel" role="dialog" aria-label="Agents and commands">
        <!-- Summary first: the same line the pill says, then each one. -->
        <div class="phead">
          <span class="ptitle">{said}</span>
          <span class="clk mono">{longest}</span>
        </div>
        <div class="plist">
          {#each numbered as { a, n } (a.id)}
            {@const act = a.running ? activityLine(a) : ''}
            <div class="row" class:done={!a.running}>
              {@render circle(a, n)}
              <span class="what">
                <span class="line1">
                  <span class="title" class:mono={isCommand(a)}>{(a.title || (isCommand(a) ? 'Command' : 'Agent')).split('\n')[0]}</span>
                </span>
                <span class="line2">
                  <span class="kind">{kindWord(a)}{a.background ? ' · in the background' : ''}{!a.running ? ' · done' : ''}</span>
                  {#if act}<span class="act mono">{act}</span>{/if}
                </span>
              </span>
              <span class="stats mono">
                {#if a.tools}<span class="tools">{a.tools} {a.tools === 1 ? 'tool' : 'tools'}</span>{/if}
                <span>{clock(elapsedMs(a, now))}</span>
              </span>
            </div>
          {/each}
        </div>
      </div>
    {/if}
  </div>
  <span class="sr" aria-live="polite">{running} running</span>
{/if}

<style>
  /* A row of its own above the composer, the pill starting on the field's left
     edge, as the desktop's does. */
  .agents {
    position: relative;
    flex: 0 1 auto;
    max-width: 100%;
    min-width: 0;
  }
  .pill {
    max-width: 100%;
    height: 28px;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 11px 0 3px;
    border: 1px solid var(--border);
    border-radius: 14px;
    background: var(--panel);
    color: var(--text);
    font-size: 13px;
    white-space: nowrap;
  }
  .pill:hover,
  .pill.on {
    border-color: var(--border-2);
  }
  /* Circles overlapping by 5, each ringed in the pill's colour so the overlap
     stays legible. */
  .stack {
    flex: none;
    display: flex;
  }
  .dot {
    flex: none;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    border: 2px solid var(--panel);
    display: grid;
    place-items: center;
    background: var(--panel-2);
    color: var(--text-2);
    font-size: 11px;
    font-weight: 500;
    line-height: 1;
  }
  .stack .dot + .dot {
    margin-left: -5px;
  }
  .dot.run {
    background: var(--run-fill);
    color: var(--accent);
  }
  .dot.more {
    color: var(--text-2);
  }
  .said {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .clk {
    flex: none;
    font-size: 12px;
    color: var(--text-3);
  }

  .scrim {
    position: fixed;
    inset: 0;
    z-index: 30;
    cursor: default;
  }
  /* The list, over the conversation and above the pill, so opening it never
     moves the composer. Capped and scrolling inside. */
  .panel {
    position: absolute;
    z-index: 31;
    left: 0;
    bottom: calc(100% + 6px);
    width: min(560px, calc(100vw - 24px));
    max-height: min(60vh, 440px);
    display: flex;
    flex-direction: column;
    background: var(--pop-bg, var(--panel));
    border: 1px solid var(--border);
    border-radius: 14px;
    box-shadow: var(--shadow-pop);
    overflow: hidden;
  }
  .phead {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 11px 14px 9px;
    border-bottom: 1px solid var(--border);
  }
  .ptitle {
    flex: 1;
    min-width: 0;
    font-size: 13px;
    font-weight: 600;
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .plist {
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 4px 0;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 7px 14px;
  }
  .row .dot {
    border-color: transparent;
  }
  .row.done {
    opacity: 0.62;
  }
  .what {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .line1,
  .line2 {
    display: flex;
    align-items: baseline;
    gap: 8px;
    min-width: 0;
  }
  .title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
    color: var(--text);
  }
  .title.mono {
    font-size: 12px;
  }
  .kind {
    flex: none;
    font-size: 12px;
    color: var(--text-3);
  }
  .act {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 11px;
    color: var(--text-4);
  }
  .stats {
    flex: none;
    display: flex;
    gap: 10px;
    font-size: 11.5px;
    color: var(--text-3);
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }
  /* A phone has room for what kind it is or what it is doing, not both: the
     kind stays, the activity goes underneath only when it fits. */
  @media (max-width: 560px) {
    .line2 {
      flex-wrap: wrap;
      row-gap: 0;
    }
    .act {
      flex-basis: 100%;
    }
    .tools {
      display: none;
    }
  }
</style>
