<script lang="ts">
  // The conversation is open in another claude process as well as here.
  //
  // Two processes writing one transcript diverge in silence (see
  // internal/server/elsewhere.go), so this is the one place kunai says so. Two
  // shapes, one card, inline where the composer is rather than a dialog: a
  // dialog takes the screen hostage to ask, and this is a choice somebody makes
  // about the thing they are already looking at.
  //
  //  - mode "resume": a resume was held back before anything started. Open a
  //    copy (a fork under a new id, which never writes the original), open
  //    anyway, or cancel.
  //  - mode "live": kunai is driving the session and the other process opened
  //    it too, so prompts are held. Continue as a copy, or dismiss.
  import { app } from '../lib/app.svelte'
  import type { ChatConnection } from '../lib/chat.svelte'

  let { mode, chat = null }: { mode: 'resume' | 'live'; chat?: ChatConnection | null } = $props()

  let busy = $state('')
  // Ticks the "active 12s ago" age; only while the card is on screen.
  let now = $state(Date.now())
  $effect(() => {
    const t = setInterval(() => (now = Date.now()), 1000)
    return () => clearInterval(t)
  })

  const terminal = $derived(mode === 'resume' ? !!app.resumeChoice?.elsewhere.terminal : !!chat?.elsewhere?.terminal)
  const where = $derived(terminal ? 'in a terminal' : 'in another Claude Code process')
  const activeAt = $derived.by(() => {
    if (mode === 'resume') {
      const c = app.resumeChoice
      return c?.elsewhere.ago_ms ? c.receivedAt - c.elsewhere.ago_ms : 0
    }
    return chat?.elsewhere?.activeAt ?? 0
  })
  const ago = $derived(activeAt ? agoText(now - activeAt) : '')

  function agoText(ms: number): string {
    const s = Math.max(0, Math.round(ms / 1000))
    if (s < 60) return `${s}s ago`
    const m = Math.round(s / 60)
    if (m < 60) return `${m}m ago`
    return `${Math.round(m / 60)}h ago`
  }

  async function act(what: string, fn: () => Promise<void>) {
    if (busy) return
    busy = what
    try {
      await fn()
    } finally {
      busy = ''
    }
  }
</script>

<div class="elsewhere" role="status">
  <svg class="ic" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="4" width="18" height="16" rx="2.5" /><path d="M7 9l3 3-3 3M12.5 15H17" /></svg>
  <div class="body">
    {#if mode === 'resume'}
      <p class="head">
        This conversation is open {where}{#if ago}<span class="ago">{` (active ${ago})`}</span>{/if}.
      </p>
      <p class="sub">Two copies writing one conversation drift apart without telling you.</p>
      <div class="acts">
        <button class="primary" disabled={!!busy} onclick={() => act('copy', () => app.chooseResume('copy'))}>
          {busy === 'copy' ? 'Opening…' : 'Open a copy'}
        </button>
        <button disabled={!!busy} onclick={() => act('anyway', () => app.chooseResume('anyway'))} title="I've closed it there">
          {busy === 'anyway' ? 'Opening…' : 'Open anyway'}<span class="hint">I've closed it there</span>
        </button>
        <button class="quiet" disabled={!!busy} onclick={() => app.chooseResume('cancel')}>Cancel</button>
      </div>
    {:else}
      <p class="head">
        This conversation is also open {where}{#if ago}<span class="ago">{` (active ${ago})`}</span>{/if}. Messages from here and there will diverge.
      </p>
      <p class="sub">Nothing more is sent from here until you choose. A turn already running finishes.</p>
      <div class="acts">
        <button class="primary" disabled={!!busy} onclick={() => act('copy', () => app.continueAsCopy())}>
          {busy === 'copy' ? 'Making a copy…' : 'Continue as a copy'}
        </button>
        <button class="quiet" disabled={!!busy} onclick={() => act('dismiss', () => app.dismissElsewhere())}>Dismiss</button>
      </div>
    {/if}
  </div>
</div>

<style>
  .elsewhere {
    max-width: 720px;
    margin: 0 auto 8px;
    display: flex;
    gap: 10px;
    padding: 11px 13px;
    background: var(--panel);
    border: 1px solid var(--border-2);
    border-left: 2px solid var(--busy);
    border-radius: var(--r);
  }
  .ic {
    flex: none;
    margin-top: 1px;
    color: var(--busy);
  }
  .body {
    flex: 1;
    min-width: 0;
  }
  .head {
    margin: 0;
    font-size: 13px;
    line-height: 1.45;
    color: var(--text);
  }
  .ago {
    color: var(--text-3);
  }
  .sub {
    margin: 3px 0 0;
    font-size: 12px;
    line-height: 1.45;
    color: var(--text-3);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 10px;
  }
  .acts button {
    display: inline-flex;
    align-items: baseline;
    gap: 6px;
    min-height: 30px;
    padding: 5px 11px;
    font: inherit;
    font-size: 12.5px;
    color: var(--text);
    background: var(--panel-2);
    border: 1px solid var(--border-2);
    border-radius: var(--r);
    cursor: pointer;
  }
  .acts button:hover:not(:disabled) {
    background: var(--panel-3);
  }
  .acts button.primary {
    color: var(--bg);
    background: var(--white);
    border-color: var(--white);
  }
  .acts button.primary:hover:not(:disabled) {
    background: var(--text);
  }
  .acts button.quiet {
    background: transparent;
    border-color: transparent;
    color: var(--text-2);
  }
  .acts button:disabled {
    opacity: 0.6;
    cursor: default;
  }
  .hint {
    font-size: 11px;
    color: var(--text-3);
  }
  @media (max-width: 560px) {
    .hint {
      display: none;
    }
  }
</style>
