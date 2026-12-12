<script lang="ts">
  import {
    getTailnetAccess,
    setTailnetAccess,
    setTailnetTag,
    getTailnetNode,
    type TailnetAccess,
  } from '../lib/api'
  import { copyText } from '../lib/clipboard'

  // Who may use this machine over the tailnet, as a settings panel.
  //
  // The tailnet is no longer the perimeter: the owner's identity on it is. Every
  // device signed in as the owner gets in, and nothing else does unless it is
  // listed here. Saving a change that would lock out the device making it is
  // refused by the server, so this panel cannot strand anybody.
  //
  // The tag switch is for kunai's own device only: tagged, it belongs to the
  // tailnet rather than acting as the owner, which is what a kunai on a box
  // somebody else could break into should do. It needs the owner's login, and
  // a policy in the tailnet that allows the tag, which is the snippet below.
  let { base = '' }: { base?: string } = $props()

  let acc = $state<TailnetAccess | null>(null)
  let nodeOn = $state(false)
  let owner = $state('')
  let allowed = $state('')
  let busy = $state(false)
  let err = $state('')
  let saved = $state(false)
  let copied = $state(false)

  function fill(a: TailnetAccess) {
    acc = a
    owner = a.owner || ''
    allowed = a.allowed.join('\n')
  }

  async function load() {
    try {
      fill(await getTailnetAccess(base))
      const n = await getTailnetNode(base).catch(() => null)
      nodeOn = !!n?.enabled
    } catch {
      acc = null
    }
  }

  $effect(() => {
    void base
    void load()
  })

  const list = $derived(
    allowed
      .split(/[\s,]+/)
      .map((s) => s.trim())
      .filter(Boolean),
  )
  const dirty = $derived(
    !!acc && (owner.trim() !== (acc.owner || '') || list.join('\n') !== acc.allowed.join('\n')),
  )

  async function save() {
    busy = true
    err = ''
    saved = false
    try {
      fill(await setTailnetAccess(base, owner.trim(), list))
      saved = true
      setTimeout(() => (saved = false), 1500)
    } catch (e) {
      err = (e as Error).message
    } finally {
      busy = false
    }
  }

  async function tag(on: boolean) {
    busy = true
    err = ''
    try {
      fill(await setTailnetTag(base, on))
    } catch (e) {
      err = (e as Error).message
    } finally {
      busy = false
    }
  }

  async function copySnippet() {
    if (!acc) return
    await copyText(acc.snippet)
    copied = true
    setTimeout(() => (copied = false), 1500)
  }

  // Prefilled from the last person this machine's device was signed in as, so
  // turning the tag on is usually one click of Save first.
  const ownerHint = $derived(acc?.last_owner || acc?.owners[0] || 'you@example.com')
</script>

{#if acc}
  <div class="st-card">
    <div class="st-row">
      <span class="st-k">
        <span class="st-name">
          {#if acc.any_user}
            Any person's device on your tailnet
          {:else}
            Your devices{acc.allowed.length ? ` and ${acc.allowed.length} more ${acc.allowed.length === 1 ? 'person' : 'people'}` : ''}
          {/if}
        </span>
        <span class="st-sub-text" class:warn={acc.any_user}>
          {#if acc.any_user}
            This machine's owner is not known, so every device signed in as a person is let in. Set the owner below.
          {:else}
            Owner: <span class="mono">{acc.owners.join(', ')}</span>. Other people and tagged devices are refused; another kunai tagged {acc.tag} only reaches what machines need from each other.
          {/if}
        </span>
      </span>
    </div>

    <div class="st-form">
      <label class="st-field">
        <span class="st-label">Owner's Tailscale login{acc.tag_device ? '' : ' (only needed when this machine is tagged)'}</span>
        <input class="st-input mono" spellcheck="false" autocomplete="off" placeholder={ownerHint} bind:value={owner} />
      </label>
      <label class="st-field">
        <span class="st-label">Also allow these people (one login per line)</span>
        <textarea class="st-textarea mono" spellcheck="false" placeholder="friend@example.com" bind:value={allowed}></textarea>
      </label>
      <div class="st-actions">
        <button class="st-btn solid" onclick={save} disabled={busy || !dirty}>{saved ? 'Saved' : 'Save'}</button>
        {#if !owner && acc.last_owner}
          <button class="st-btn ghost" onclick={() => (owner = acc?.last_owner ?? '')}>Use {acc.last_owner}</button>
        {/if}
      </div>
    </div>

    {#if nodeOn || acc.tag_device}
      <div class="st-row">
        <span class="st-k">
          <span class="st-name">
            Join as {acc.tag}
            {#if acc.tag_device}<span class="st-badge">{acc.tag_active ? 'Tagged' : 'Waiting'}</span>{/if}
          </span>
          <span class="st-sub-text">
            The device then belongs to your tailnet instead of acting as you, so it reaches only what your
            access policy allows. Paste the policy below into your tailnet's access controls first.
            {#if acc.tag_device && !acc.tag_active}
              The device asks for a fresh sign-in to take the tag.
            {/if}
          </span>
        </span>
        <button
          class="st-btn"
          class:ghost={acc.tag_device}
          onclick={() => tag(!acc?.tag_device)}
          disabled={busy || (!acc.tag_device && !acc.owner)}
          title={!acc.tag_device && !acc.owner ? "Save the owner's login first" : ''}
        >
          {acc.tag_device ? 'Untag' : 'Tag'}
        </button>
      </div>
      <div class="st-row snip">
        <pre class="mono">{acc.snippet}</pre>
        <button class="st-btn" onclick={copySnippet}>{copied ? 'Copied' : 'Copy'}</button>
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
  .mono {
    font-family: var(--mono, monospace);
    font-size: 11.5px;
  }
  .st-name {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .snip {
    align-items: flex-start;
  }
  pre {
    flex: 1 1 auto;
    min-width: 0;
    margin: 0;
    overflow-x: auto;
    color: var(--text-2);
    line-height: 1.5;
  }
</style>
