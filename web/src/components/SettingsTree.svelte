<script lang="ts">
  import { app } from '../lib/app.svelte'
  import { looksLikeLaptop, type Reach } from '../lib/sidebarTree'
  import { machineName, settingsRows, TINT, type Row, type Section } from '../lib/settingsTree'
  import SettingsIcon from './SettingsIcon.svelte'

  // The Settings tree (S7, machine-first), where the sidebar's sessions were:
  // "Back to sessions", then "App" and this device's pages, then every
  // machine with its own, the one Settings is about open and the rest folded.
  // The same curved guides as the session tree. The page on screen is a white
  // card.
  let { back = true }: { back?: boolean } = $props()

  const TITLES: Record<Section, string> = {
    appearance: 'Appearance',
    notifications: 'Notifications',
    machines: 'Machines',
    accounts: 'Accounts',
    providers: 'Providers',
    channels: 'Channels',
    network: 'Network',
    unattended: 'Unattended',
    reviews: 'Reviews',
  }

  const selfId = $derived(app.machines.find((m) => m.self)?.id ?? '')
  const current = $derived(app.settingsMachine || selfId)
  let byHand = $state<Record<string, boolean>>({})
  function reachOf(m: { self?: boolean; online: boolean; checked?: boolean }): Reach {
    if (m.self || m.online) return 'online'
    return m.checked ? 'offline' : 'checking'
  }
  const rows = $derived<Row[]>(
    settingsRows(
      app.machines.map((m) => ({ id: m.id, label: m.label, self: !!m.self, reach: reachOf(m), laptop: looksLikeLaptop(m.label) })),
      current,
      byHand,
    ),
  )
  const isOn = (machine: string | null, s: Section) =>
    app.showSettings &&
    !app.settingsIndex &&
    app.settingsSection === s &&
    (machine === null || (app.settingsMachine || selfId) === machine)

  function pick(machine: string | null, s: Section) {
    app.setSettingsSection(s, machine === null ? app.settingsMachine : machine === selfId ? '' : machine)
  }
  function toggle(id: string, open: boolean) {
    byHand = { ...byHand, [id]: !open }
  }
  // Becoming current opens a machine whatever it was set to by hand.
  let lastCurrent = ''
  $effect(() => {
    const c = current
    if (c && c !== lastCurrent) {
      if (lastCurrent) {
        const next = { ...byHand }
        delete next[c]
        delete next[lastCurrent]
        byHand = next
      }
      lastCurrent = c
    }
  })
</script>

<div class="stree">
  {#if back}
    <button class="backrow" onclick={() => app.closeView()}>
      <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M19 12H5M11 18l-6-6 6-6" /></svg>
      Back to sessions
    </button>
    <h2 class="title">Settings</h2>
  {/if}
  <div class="rows" role="tree" aria-label="Settings">
    {#each rows as r, i (r.node.kind === 'page' ? `p:${r.node.machine}:${r.node.section}` : r.node.kind === 'machine' ? `m:${r.node.m.id}` : `a:${i}`)}
      <div class="tr" class:gap={i > 0 && r.depth === 0} role="treeitem" aria-level={r.depth + 1} aria-selected={r.node.kind === 'page' && isOn(r.node.machine, r.node.section)}>
        {#each r.rails as goesOn, j (j)}
          {#if goesOn}<span class="gl" style="left:{j * 26 + 15}px"></span>{/if}
          {#if j + 1 === r.depth}<span class="elbow" style="left:{j * 26 + 15}px"></span>{/if}
        {/each}
        {#if r.kids}<span class="gl kid" style="left:{r.depth * 26 + 15}px"></span>{/if}
        <div class="tc" style="padding-left:{r.depth * 26}px">
          {#if r.node.kind === 'app'}
            <div class="head">
              <svg class="hi" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4.5" width="18" height="12" rx="2" /><path d="M9 20h6M12 16.5V20" /></svg>
              <span class="hl">App</span>
            </div>
          {:else if r.node.kind === 'machine'}
            {@const m = r.node.m}
            {@const open = r.node.open}
            {@const nm = machineName(m)}
            <button class="head mh" class:off={m.reach === 'offline'} onclick={() => toggle(m.id, open)} aria-expanded={open} title={nm.host || m.label}>
              {#if m.laptop}
                <svg class="hi" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="5" width="16" height="11" rx="1.5" /><path d="M2 19h20" /></svg>
              {:else}
                <svg class="hi" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="4" width="17" height="7" rx="1.5" /><rect x="3.5" y="13" width="17" height="7" rx="1.5" /><path d="M7 7.5h.01M7 16.5h.01" /></svg>
              {/if}
              <span class="hl">{nm.name}</span>
              <span class="reach {m.reach}" aria-label={m.reach}></span>
              {#if m.reach !== 'online'}<span class="note">{m.reach === 'offline' ? 'offline' : 'checking'}</span>{/if}
            </button>
          {:else}
            {@const n = r.node}
            <button class="page" class:on={isOn(n.machine, n.section)} onclick={() => pick(n.machine, n.section)} aria-current={isOn(n.machine, n.section) ? 'page' : undefined}>
              <span class="sq {TINT[n.section]}"><SettingsIcon section={n.section} size={13} /></span>
              <span class="pl">{TITLES[n.section]}</span>
              {#if n.section === 'machines'}<span class="pc mono">{app.machines.length}</span>{/if}
            </button>
          {/if}
        </div>
      </div>
    {/each}
  </div>
</div>

<style>
  .stree {
    --rowh: 34px;
    padding: 6px 10px 16px;
  }
  @media (pointer: coarse), (max-width: 860px) {
    .stree {
      --rowh: 44px;
    }
  }
  .backrow {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 36px;
    padding: 0 8px;
    border-radius: 8px;
    font-size: 14px;
    color: var(--text-2);
    text-align: left;
  }
  .backrow:hover {
    background: var(--hov);
    color: var(--text);
  }
  .title {
    margin: 10px 8px 6px;
    padding-top: 12px;
    border-top: 1px solid var(--rule);
    font-size: 18px;
    font-weight: 600;
    letter-spacing: -0.01em;
    color: var(--text);
  }
  .tr {
    position: relative;
    min-height: var(--rowh);
  }
  .tr.gap {
    margin-top: 8px;
  }
  .tc {
    position: relative;
  }
  .gl {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 1px;
    background: var(--guide);
    pointer-events: none;
  }
  .gl.kid {
    top: calc(var(--rowh) / 2 + 8px);
    bottom: 0;
  }
  .elbow {
    position: absolute;
    top: 0;
    width: 9px;
    height: calc(var(--rowh) / 2 + 1px);
    border-left: 1px solid var(--guide);
    border-bottom: 1px solid var(--guide);
    border-bottom-left-radius: 6px;
    pointer-events: none;
  }
  .head {
    width: 100%;
    height: var(--rowh);
    display: flex;
    align-items: center;
    padding: 0 8px;
    border-radius: 8px;
    font-size: 13px;
    color: var(--text-2);
    text-align: left;
  }
  .mh:hover {
    background: var(--hov);
  }
  .hi {
    flex: none;
    color: var(--text-3);
  }
  .hl {
    margin-left: 10px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 600;
  }
  .mh.off .hl {
    font-weight: 500;
    color: var(--text-3);
  }
  .reach {
    flex: none;
    width: 6px;
    height: 6px;
    margin-left: 7px;
    border-radius: 50%;
  }
  .reach.online {
    background: var(--live);
  }
  .reach.checking {
    background: var(--dot-rest);
  }
  .reach.offline {
    border: 1px solid var(--text-4);
  }
  .note {
    margin-left: auto;
    font-size: 11.5px;
    color: var(--text-3);
  }
  .page {
    width: 100%;
    height: var(--rowh);
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 8px;
    border-radius: 8px;
    border: 1px solid transparent;
    font-size: 14px;
    color: var(--text);
    text-align: left;
  }
  .page:hover {
    background: var(--hov);
  }
  .page.on {
    background: var(--sel);
    border-color: var(--sel-line);
    box-shadow: var(--row-shadow);
  }
  .pl {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pc {
    flex: none;
    font-size: 11px;
    color: var(--text-4);
  }
  .sq {
    flex: none;
    width: 22px;
    height: 22px;
    border-radius: 7px;
    display: grid;
    place-items: center;
  }
  .sq.blue {
    background: var(--tint-blue-bg);
    color: var(--tint-blue);
  }
  .sq.green {
    background: var(--tint-green-bg);
    color: var(--tint-green);
  }
  .sq.purple {
    background: var(--tint-purple-bg);
    color: var(--tint-purple);
  }
  .sq.peach {
    background: var(--tint-peach-bg);
    color: var(--tint-peach);
  }
  .sq.grey {
    background: var(--tint-grey-bg);
    color: var(--tint-grey);
  }
</style>
