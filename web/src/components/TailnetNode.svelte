<script lang="ts">
  import { getTailnetNode, setTailnetNode, restartKunai, type TailnetNodeStatus } from '../lib/api'
  import { copyText } from '../lib/clipboard'

  // kunai as a device of its own on the tailnet, as a settings panel.
  //
  // Everything here is a button. It used to tell you to start kunai with a
  // flag, which is a setting that sends you to a terminal, so it was not a
  // setting at all. Now:
  //   Turn on   starts the device at once (no restart) and remembers it.
  //   Sign in   is the one link that joins it to your tailnet.
  //   Restart   finishes the one step that needs it -- using the new address
  //             for notifications and previews -- and says first what it costs.
  //   Turn off  stops the device and keeps its identity, so turning it back on
  //             needs no second sign-in.
  //
  // It follows the device while something is still happening and stops once it
  // is settled, because then nothing changes on a timescale worth polling.
  let { base = '' }: { base?: string } = $props()

  let st = $state<TailnetNodeStatus | null>(null)
  let busy = $state(false)
  let err = $state('')
  let copied = $state(false)
  // Set while kunai restarts: it is briefly unreachable, which is not a fault.
  let restarting = $state(false)

  async function load() {
    try {
      st = await getTailnetNode(base)
      if (restarting) restarting = false // it answered: it is back
    } catch {
      if (!restarting) st = null
    }
  }

  const settled = $derived(
    !restarting &&
      !!st &&
      !st.restart_needed &&
      (!st.enabled || (st.state === 'running' && !!st.serving && !!st.cert_ready)),
  )

  $effect(() => {
    void base
    void load()
  })
  $effect(() => {
    if (settled) return
    const t = setInterval(load, 2000)
    return () => clearInterval(t)
  })

  async function flip(on: boolean) {
    busy = true
    err = ''
    try {
      st = await setTailnetNode(base, on)
    } catch (e) {
      err = (e as Error).message
    } finally {
      busy = false
    }
  }

  async function restart() {
    busy = true
    err = ''
    try {
      await restartKunai(base)
      restarting = true
    } catch (e) {
      err = (e as Error).message
    } finally {
      busy = false
    }
  }

  // Within a month of lapsing, the expiry stops being a fact and becomes a
  // warning: after it the phone's link simply stops working.
  const expiry = $derived(st?.key_expiry ? new Date(st.key_expiry) : null)
  const expiresSoon = $derived(
    !!expiry && expiry.getTime() - Date.now() < 30 * 24 * 3600 * 1000,
  )
  const expiryText = $derived(
    expiry ? expiry.toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' }) : '',
  )
  const closes = $derived(st?.running_sessions ?? 0)

  async function copy() {
    if (!st?.url) return
    await copyText(st.url)
    copied = true
    setTimeout(() => (copied = false), 1500)
  }
</script>

{#if restarting}
  <div class="st-card">
    <div class="st-row">
      <span class="st-k">
        <span class="st-name"><span class="st-dot warn"></span>Restarting kunai</span>
        <span class="st-sub-text">Back in a few seconds. This page reconnects on its own.</span>
      </span>
    </div>
  </div>
{:else if st}
  <div class="st-card">
    {#if !st.enabled}
      <div class="st-row">
        <span class="st-k">
          <span class="st-name">Off</span>
          <span class="st-sub-text">
            Gives this machine its own device on your tailnet, with its own address. The
            Tailscale app on this machine is then not needed.
          </span>
        </span>
        <button class="st-btn solid" onclick={() => flip(true)} disabled={busy}>
          {busy ? 'Turning on…' : 'Turn on'}
        </button>
      </div>
    {:else if st.state === 'needs_login'}
      <div class="st-row">
        <span class="st-k">
          <span class="st-name">Sign in {st.hostname}</span>
          <span class="st-sub-text">
            Opens Tailscale. The account you sign in with decides which tailnet this
            device joins.
          </span>
        </span>
        {#if st.auth_url}
          <a class="st-btn solid" href={st.auth_url} target="_blank" rel="noreferrer">Sign in</a>
        {/if}
      </div>
    {:else if st.state === 'running'}
      <div class="st-row">
        <span class="st-k">
          <span class="st-name">
            <span class="st-dot" class:on={st.serving && st.cert_ready} class:warn={!st.serving || !st.cert_ready}></span>
            On your tailnet as {st.hostname}
          </span>
          {#if st.url}
            <span class="st-sub-text mono">{st.url}</span>
          {/if}
          {#if st.serving && !st.cert_ready}
            <!-- Said, because the alternative is a browser tab that times out
                 on a device that is up, which reads as broken. -->
            <span class="st-sub-text warn">
              Getting its HTTPS certificate. First time only; give it a minute before opening the address.
            </span>
          {/if}
          {#if expiry}
            <span class="st-sub-text" class:warn={expiresSoon}>
              Sign-in expires {expiryText}{expiresSoon ? '. Turn off key expiry for this device in the Tailscale admin console.' : ''}
            </span>
          {/if}
        </span>
        {#if st.url && st.serving && st.cert_ready}
          <button class="st-btn" onclick={copy}>{copied ? 'Copied' : 'Copy'}</button>
        {/if}
      </div>
    {:else}
      <div class="st-row">
        <span class="st-k">
          <span class="st-name">Connecting to your tailnet</span>
          <span class="st-sub-text">{st.hostname}</span>
        </span>
      </div>
    {/if}

    {#if st.restart_needed}
      <!-- The one step a restart is genuinely needed for, said with its cost
           before the button rather than discovered after it. -->
      <div class="st-row">
        <span class="st-k">
          <span class="st-name">
            {st.enabled ? 'Use this address everywhere' : 'Finish turning it off'}
          </span>
          <span class="st-sub-text" class:warn={closes > 0}>
            {st.enabled
              ? 'Notifications and previews switch to it after a restart.'
              : 'Previews, public links and notifications go back to normal after a restart.'}
            {closes > 0
              ? ` ${closes} running ${closes === 1 ? 'session closes' : 'sessions close'}; reopen ${closes === 1 ? 'it' : 'them'} from Recent.`
              : ''}
          </span>
        </span>
        <button class="st-btn quiet" onclick={restart} disabled={busy}>Restart kunai</button>
      </div>
    {/if}

    {#if st.enabled && st.error}
      <div class="st-row">
        <span class="st-k">
          <span class="st-sub-text bad">{st.error}</span>
        </span>
      </div>
    {/if}

    {#if st.enabled}
      <div class="st-row">
        <span class="st-k">
          <span class="st-sub-text">Turning it off keeps the sign-in, so turning it back on is one click.</span>
        </span>
        <button class="st-btn ghost" onclick={() => flip(false)} disabled={busy}>Turn off</button>
      </div>
    {/if}

    {#if err}
      <div class="st-row">
        <span class="st-k"><span class="st-sub-text bad">{err}</span></span>
      </div>
    {/if}
  </div>
{/if}

<style>
  /* Rows, labels and buttons come from settings.css. Only what this panel adds. */
  .mono {
    font-family: var(--mono, monospace);
    font-size: 11.5px;
  }
  .st-name {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
</style>
