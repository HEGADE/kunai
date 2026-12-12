<script lang="ts">
  import { themeStore } from '../lib/theme.svelte'

  // The top bar's moon and sun, as in the desktop app: a moon on the light
  // page (press it to go dark), a sun on the dark one. The switch grows from
  // this button (lib/theme.svelte.ts), and a press mid-sweep runs it back.
  let { size = 32 }: { size?: number } = $props()

  function toggle(e: MouseEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect()
    themeStore.toggle({ x: r.left + r.width / 2, y: r.top + r.height / 2 })
  }
  const dark = $derived(themeStore.theme === 'dark')
</script>

<button
  class="tt"
  style="--tt:{size}px"
  onclick={toggle}
  aria-label={dark ? 'Switch to light' : 'Switch to dark'}
  title={dark ? 'Light' : 'Dark'}
>
  {#if dark}
    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><circle cx="12" cy="12" r="4" /><path d="M12 2.5v2M12 19.5v2M4.6 4.6l1.4 1.4M18 18l1.4 1.4M2.5 12h2M19.5 12h2M4.6 19.4L6 18M18 6l1.4-1.4" /></svg>
  {:else}
    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M20 14.5A8.5 8.5 0 019.5 4a8.5 8.5 0 1010.5 10.5z" /></svg>
  {/if}
</button>

<style>
  .tt {
    flex: none;
    display: grid;
    place-items: center;
    width: var(--tt);
    height: var(--tt);
    border-radius: 50%;
    border: 1px solid var(--border);
    background: var(--panel);
    color: var(--text-2);
  }
  .tt:hover {
    color: var(--text);
    border-color: var(--border-2);
  }
</style>
