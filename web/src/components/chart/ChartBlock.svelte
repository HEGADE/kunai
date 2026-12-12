<script lang="ts">
  // A render_chart call, drawn in the reply where the model called it.
  //
  // It is promoted OUT of the collapsed tool group (lib/turns.ts) because a
  // chart is part of the answer rather than a record of the work: a picture
  // behind a "3 tool calls" disclosure is a picture nobody sees. Under it sit
  // two quiet disclosures. Data is the table view the dataviz rules require,
  // so no value is reachable only by hovering and colour is never the only
  // way to tell series apart; Spec is the call itself, for anybody who wants
  // to see what the model asked for or reuse it.
  import Chart from './Chart.svelte'
  import { parseSpec, derive, slotsOf } from '../../lib/chart/model'
  import { formatValue } from '../../lib/chart/scale'
  import { copyText } from '../../lib/clipboard'

  let { input }: { input: unknown } = $props()

  const spec = $derived(parseSpec(input))
  let open = $state<'' | 'data' | 'spec'>('')
  let copied = $state(false)

  const json = $derived(JSON.stringify(input, null, 2))
  const table = $derived.by(() => {
    if (!spec) return null
    const m = derive(spec)
    const series = m.series.length ? m.series : ['']
    const slots = slotsOf(spec, m)
    return { series, slots, unit: spec.y.unit ?? '' }
  })

  function toggle(k: 'data' | 'spec') {
    open = open === k ? '' : k
  }
  async function copy() {
    await copyText(json)
    copied = true
    setTimeout(() => (copied = false), 1200)
  }
</script>

{#if spec}
  <figure class="chartblock">
    <Chart {spec} />
    <div class="cap">
      <button type="button" class:on={open === 'data'} aria-expanded={open === 'data'} onclick={() => toggle('data')}>Data</button>
      <button type="button" class:on={open === 'spec'} aria-expanded={open === 'spec'} onclick={() => toggle('spec')}>Spec</button>
    </div>
    {#if open === 'data' && table}
      <div class="tablewrap">
        <table>
          <thead>
            <tr>
              <th>{spec.x.label || spec.x.field}</th>
              {#each table.series as s, i (i)}<th class="num">{s || spec.y.label || spec.y.field}</th>{/each}
            </tr>
          </thead>
          <tbody>
            {#each table.slots as sl, i (i)}
              <tr>
                <td>{sl.label}</td>
                {#each table.series as s, j (j)}
                  <td class="num">{sl.values.has(s) ? formatValue(sl.values.get(s) as number, table.unit) : ''}</td>
                {/each}
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {:else if open === 'spec'}
      <div class="spec">
        <button type="button" class="copy" onclick={copy}>{copied ? 'Copied' : 'Copy'}</button>
        <pre class="mono">{json}</pre>
      </div>
    {/if}
  </figure>
{/if}

<style>
  .chartblock {
    margin: 6px 0 4px;
    max-width: 720px;
  }
  .cap {
    display: flex;
    gap: 2px;
    margin-top: 4px;
  }
  .cap button {
    font-size: 11.5px;
    color: var(--text-4);
    padding: 2px 6px;
    margin-left: -6px;
    margin-right: 6px;
    border-radius: var(--r-sm);
  }
  .cap button:hover,
  .cap button.on {
    color: var(--text-2);
  }
  .tablewrap {
    max-height: 260px;
    overflow: auto;
    margin-top: 4px;
    border: 1px solid var(--border);
    border-radius: var(--r-sm);
  }
  table {
    border-collapse: collapse;
    width: 100%;
    font-size: 12px;
  }
  th,
  td {
    padding: 4px 10px;
    text-align: left;
    border-bottom: 1px solid var(--panel-3);
    color: var(--text-2);
    white-space: nowrap;
  }
  th {
    color: var(--text-3);
    font-weight: 500;
    position: sticky;
    top: 0;
    background: var(--bg);
  }
  .num {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .spec {
    position: relative;
    margin-top: 4px;
  }
  .spec pre {
    max-height: 260px;
    overflow: auto;
    margin: 0;
    padding: 10px 12px;
    font-size: 12px;
    color: var(--text-2);
    background: var(--panel);
    border-radius: var(--r-sm);
  }
  .copy {
    position: absolute;
    top: 6px;
    right: 8px;
    font-size: 11.5px;
    color: var(--text-3);
  }
  .copy:hover {
    color: var(--text);
  }
</style>
