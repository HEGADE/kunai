<script lang="ts">
  import { onMount, setContext } from 'svelte'
  import { app } from './lib/app.svelte'
  import { DELEGATES, type DelegateResolver } from './lib/delegate'
  import { reviewDraft } from './lib/api'
  import Sidebar from './components/Sidebar.svelte'
  import Chat from './components/Chat.svelte'
  import ReviewView from './components/ReviewView.svelte'
  import Home from './components/Home.svelte'
  import NewSession from './components/NewSession.svelte'
  import Settings from './components/Settings.svelte'
  import Usage from './components/Usage.svelte'
  import AllSessions from './components/AllSessions.svelte'
  import { applyThemeColor, themeColorFor } from './lib/themeColor'
  import { themeStore } from './lib/theme.svelte'
  import PinGate from './components/PinGate.svelte'
  import Lightbox from './components/Lightbox.svelte'
  import Toast from './components/Toast.svelte'
  import ThemeToggle from './components/ThemeToggle.svelte'
  import { lanPin } from './lib/lanpin.svelte'

  // Keep the browser's own chrome (the status bar behind the notch, the address
  // bar below) matching whatever is actually at the top of the screen. On the
  // nightly channel the sidebar header is a night-sky purple, and a black status
  // bar above it read as a rendering fault rather than a design.
  $effect(() => {
    applyThemeColor(
      themeColorFor({ nightly: app.isNightly, fullView: !!app.chat || !!app.view, theme: themeStore.theme }),
    )
  })

  // A delegate call's card finds the session it started among the sessions
  // the app already lists (live first, then Recent), matched on the tool_use
  // id the server tagged it with. See lib/delegate.ts.
  setContext<DelegateResolver>(DELEGATES, {
    find(toolUseId) {
      const live = app.sessions.find((m) => m.delegate?.tool_use_id === toolUseId)
      if (live?.delegate) {
        const start = app.liveTurnStart(live)
        const since = start || (live.state === 'starting' ? Date.parse(live.created_at) : 0)
        return { machineId: live.machineId, id: live.id, tag: live.delegate, live: true, since }
      }
      const past = app.history.find((h) => h.delegate?.tool_use_id === toolUseId)
      if (past?.delegate) return { machineId: past.machineId, id: past.id, tag: past.delegate, live: false, since: 0 }
      return undefined
    },
    open(c) {
      if (c.live) return app.open(c.machineId, c.id)
      // A finished child that has closed reopens from its transcript, on the
      // account it ran on, like any Recent row.
      const h = app.history.find((x) => x.machineId === c.machineId && x.id === c.id)
      if (!h) return
      void app
        .resumeChecked(c.machineId, { cwd: h.cwd, resume: h.id, title: h.title, cli: h.cli }, (meta) => {
          app.open(c.machineId, meta.id)
          app.refresh()
        })
        .catch((e) => (app.actionError = (e as Error).message))
    },
  })

  onMount(() => {
    app.startPolling()
    app.initRouting()
    const onVis = () => {
      if (document.visibilityState === 'visible') app.refresh()
    }
    document.addEventListener('visibilitychange', onVis)
    return () => document.removeEventListener('visibilitychange', onVis)
  })

  // Whether the open session is a pull-request review, which decides which whole
  // screen renders. Never guessed from the title, which a rename would break.
  //
  // Answered from the session list first, because the list is already in hand
  // when the session opens and the server tags it. Asking the server per session
  // was the only source, and until that round trip came back the app rendered
  // the ordinary transcript: opening a finished review therefore showed a dead
  // conversation ("this session has ended", with a Reopen button that cannot
  // work, since the checkout it read was swept when it finished) and only then
  // became the review. The probe stays as the fallback for a session neither
  // list has yet, and while nothing knows, NOTHING renders: a blank moment is
  // honest, and the wrong screen is not.
  let reviewOf = $state<Record<string, boolean>>({})
  const key = $derived(app.chat ? `${app.activeMachineId}:${app.chat.sessionId}` : '')
  const listed = $derived(
    app.chat ? app.isReviewSession(app.activeMachineId ?? '', app.chat.sessionId) : undefined,
  )
  const probed = $derived(key ? reviewOf[key] : undefined)
  const isReview = $derived(listed ?? probed ?? false)
  const settled = $derived(listed !== undefined || probed !== undefined)
  // The review takes the window. Not while you are arguing with it in the chat:
  // that is an ordinary conversation and wants the ordinary shell around it.
  const reviewFull = $derived(isReview && !app.reviewChat)
  $effect(() => {
    const k = key
    const chat = app.chat
    if (!k || !chat || k in reviewOf || listed !== undefined) return
    reviewDraft(app.baseForMachine(app.activeMachineId ?? ''), chat.sessionId)
      .then(() => (reviewOf = { ...reviewOf, [k]: true }))
      .catch(() => (reviewOf = { ...reviewOf, [k]: false }))
  })
  // Opening a different session starts on its findings again, not wherever the
  // last one was left.
  $effect(() => {
    void key
    app.reviewChat = false
  })
</script>

<!-- Over everything, and only once the server has actually refused something. On
     loopback and over the tailnet nothing 401s, so this never appears there. -->
{#if lanPin.required}
  <PinGate />
{/if}

<!-- One viewer for every picture in the app; see lib/lightbox.svelte.ts for why
     it is not per-message state. Renders nothing until an image asks to be shown. -->
<Lightbox />
<Toast />

<!-- data-full marks "the main pane is showing a whole view, not the dashboard",
     which on a phone is what decides whether the sidebar or the pane is on
     screen. A session used to be the only thing that could claim it; Usage is a
     route now, so it claims it too. -->
<!-- A review takes the whole window.
     It is a reading surface with two columns of its own and a decision to make
     at the end of it, and the session list beside it is a list of things you are
     deliberately not doing right now. Nothing in the sidebar is reachable from
     inside a review anyway: the way out is the review's own header, which is why
     that header had to grow one. -->
<div
  class="shell"
  data-full={app.chat || app.view ? 'true' : undefined}
  class:collapsed={!app.sidebarOpen || reviewFull}
>
  <aside class="sidebar"><Sidebar /></aside>
  <main class="main">
    <!-- The places, each a route. They render in the main pane rather than over
         it: a modal is for a decision you are making on top of what you were
         doing, and settings, accounts, providers and channels are none of them.
         See VIEW_PATHS in lib/app.svelte.ts. -->
    {#if app.showUsage}
      <div class="pane"><Usage /></div>
    {:else if app.showSettings}
      <!-- Accounts, Providers and Channels are sections of Settings rather than
           views of their own. They were pages here, which meant Accounts existed
           twice: this one with the real sign-in flow, and a second list inside
           Settings that linked across to it. -->
      <div class="pane"><Settings /></div>
    {:else if app.chat}
      <!-- A review session opens on its findings rather than on the transcript.
           The conversation is one click away (the view's Conversation button),
           because arguing with the reviewer is the thing kunai has that a CI
           reviewer does not; it is just not where you start. -->
      {#if isReview && !app.reviewChat}
        <div class="pane">
          <ReviewView sessionId={app.chat.sessionId} machineId={app.activeMachineId ?? ''} />
        </div>
      {:else if settled || app.reviewChat}
        <div class="pane"><Chat chat={app.chat} /></div>
      {:else}
        <!-- Nothing yet knows which of the two this is. Holding for one round
             trip beats a transcript that turns into a review under the reader. -->
        <div class="pane"></div>
      {/if}
    {:else}
      <!-- The New session screen's own bar, as the desktop draws it: the
           screen's name, and the moon or sun at the far right. With the
           sidebar collapsed it also holds the way back to it, since the
           sidebar's own header (where the toggle lives) is gone. -->
      <header class="dashbar">
        {#if !app.sidebarOpen}
          <button class="rail-toggle" onclick={() => app.toggleSidebar()} aria-label="Show sidebar" title="Show sidebar">
            <svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="4" width="19" height="16" rx="2.5" /><path d="M9 4v16" /></svg>
          </button>
        {/if}
        <span class="dtitle">New session</span>
        <span class="dashtheme"><ThemeToggle size={30} /></span>
      </header>
      <div class="dash"><Home /></div>
    {/if}
  </main>
</div>

<!-- What is left as an overlay, and it is the right test: New session is a
     decision you make on top of what you are looking at, and so is the full
     session list. Both hand you back to where you were. -->
{#if app.showNew}
  <NewSession />
{/if}
{#if app.showAllSessions}
  <AllSessions />
{/if}

<style>
  .shell {
    height: 100dvh;
    display: grid;
    grid-template-columns: var(--sidebar-w) 1fr;
  }
  .sidebar {
    border-right: 1px solid var(--a-rule);
    min-width: 0;
    overflow: hidden;
  }
  .shell.collapsed {
    grid-template-columns: 1fr;
  }
  .shell.collapsed .sidebar {
    display: none;
  }
  .main {
    position: relative;
    min-width: 0;
    overflow: hidden;
    background: var(--bg);
    display: flex;
    flex-direction: column;
  }
  /* The tab strip sits above the session; the chat takes whatever is left. */
  .pane {
    flex: 1;
    min-height: 0;
  }
  .dashbar {
    flex: none;
    height: 54px;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 9px 0 25px;
    color: var(--a-ink);
  }
  .dtitle {
    flex: 1;
    min-width: 0;
    font-size: 15px;
    line-height: 20px;
    font-weight: 600;
    letter-spacing: -0.18px;
  }
  .rail-toggle {
    flex: none;
    width: 30px;
    height: 30px;
    margin-left: -12px;
    border-radius: 7px;
    display: grid;
    place-items: center;
    color: var(--a-soft);
  }
  .rail-toggle:hover {
    background: var(--a-hover);
  }
  .dashtheme {
    display: flex;
  }
  .dashtheme :global(.tt) {
    border-color: var(--a-line);
    background: var(--a-surface);
    color: var(--a-soft);
  }
  @media (max-width: 860px) {
    .dashbar {
      display: none;
    }
  }
  .dash {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }

  /* Phone: one column; show the sidebar until a session is open, then the chat.
     Desktop's collapsed state must not hide the phone home screen. */
  @media (max-width: 860px) {
    .shell,
    .shell.collapsed {
      grid-template-columns: 1fr;
    }
    .shell.collapsed .sidebar {
      display: block;
    }
    .sidebar {
      border-right: none;
    }
    .shell[data-full] .sidebar {
      display: none;
    }
    .shell:not([data-full]) .main {
      display: none;
    }
  }
</style>
