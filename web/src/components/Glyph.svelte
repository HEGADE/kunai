<script lang="ts">
  // One of the desktop's glyphs (lib/glyphs.ts), in currentColor.
  import { GLYPHS } from '../lib/glyphs'

  let { name, size = 18, cls = '' }: { name: string; size?: number; cls?: string } = $props()
  const g = $derived(GLYPHS[name])
</script>

{#if g}
  <svg
    class="glyph {cls}"
    width={size}
    height={size}
    viewBox={g.vb}
    fill="none"
    stroke="currentColor"
    stroke-width={g.w}
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true">{@html g.body}</svg>
{/if}

<style>
  .glyph {
    flex: none;
    display: block;
  }
</style>
