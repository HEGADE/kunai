<script lang="ts">
  import { getTailnetNode, type TailnetNodeStatus } from '../lib/api'
  import { copyText } from '../lib/clipboard'

  // kunai as a device of its own on the tailnet, as a settings panel.
  //
  // The one moment this panel really matters is the first run: the node has to
  // be signed in by a person, and the link that does it otherwise exists only in
  // a log file. So the sign-in link is the panel's single filled button, and it
  // is gone the moment the node has joined.
  //
  // It follows the node while something is still happening (starting, waiting
  // for a sign-in, failing to serve) and stops once it is running and serving,
  // because then nothing changes on a timescale worth polling for.
  let { base = '' }: { base?: string } = $props()

  let st = $state<TailnetNodeStatus | null>(null)
  let copied = $state(false)

  async function load() {
    try {
      st = await getTailnetNode(base)
    } catch {
      st = null
    }
  }

  const settled = $derived(!st?.enabled || (st.state === 'running' && st.serving))

  $effect(() => {
    void base
    void load()
  })
  $effect(() => {
    if (settled) return
    const t = setInterval(load, 2000)
    return () => clearInterval(t)
  })

  // Within a month of lapsing, the expiry stops being a fact and becomes a
  // warning: after it the phone's link simply stops working.
  const expiry = $derived(st?.key_expiry ? new Date(st.key_expiry) : null)
  const expiresSoon = $derived(
    !!expiry && expiry.getTime() - Date.now() < 30 * 24 * 3600 * 1000,
  )
  const expiryText = $derived(
    expiry ? expiry.toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' }) : '',
  )

  async function copy() {
    if (!st?.url) return
    await copyText(st.url)
    copied = true
    setTimeout(() => (copied = false), 1500)
  }
</script>

{#if st}
  <div class="st-card">
    {#if !st.enabled}
      <div class="st-row">
        <span class="st-k">
          <span class="st-name">Off</span>
          <span class="st-sub-text">
            Start kunai with <code>-tsnet</code> to give this machine its own device on your
            tailnet, with its own address. The Tailscale app on this machine is then not
            needed.
          </span>
        </span>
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
            <span class="st-dot" class:on={st.serving} class:warn={!st.serving}></span>
            On your tailnet as {st.hostname}
          </span>
          {#if st.url}
            <span class="st-sub-text mono">{st.url}</span>
          {/if}
          {#if st.serving && !st.adopted}
            <span class="st-sub-text warn">
              Restart kunai to use this address for notifications and previews.
            </span>
          {/if}
          {#if expiry}
            <span class="st-sub-text" class:warn={expiresSoon}>
              Sign-in expires {expiryText}{expiresSoon ? '. Turn off key expiry for this device in the Tailscale admin console.' : ''}
            </span>
          {/if}
        </span>
        {#if st.url && st.serving}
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
    {#if st.enabled && st.error}
      <div class="st-row">
        <span class="st-k">
          <span class="st-sub-text bad">{st.error}</span>
        </span>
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
  code {
    font-family: var(--mono, monospace);
    font-size: 11.5px;
  }
  .st-name {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
</style>
