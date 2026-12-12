<script lang="ts">
  import type { Section } from '../lib/settingsTree'

  // One glyph per Settings page, in the app's own hand: 24 viewBox, round caps.
  // Shared by the tree's tinted squares and each page's heading.
  let { section, size = 14, stroke = 2 }: { section: Section; size?: number; stroke?: number } = $props()
</script>

<svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width={stroke} stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
  {#if section === 'appearance'}
    <circle cx="12" cy="12" r="8.5" /><path d="M12 3.5v17a8.5 8.5 0 000-17z" fill="currentColor" />
  {:else if section === 'notifications'}
    <path d="M18 8a6 6 0 10-12 0c0 6-2.5 7.5-2.5 7.5h17S18 14 18 8z" /><path d="M13.7 19a2 2 0 01-3.4 0" />
  {:else if section === 'machines'}
    <rect x="3" y="4" width="18" height="7" rx="2" /><rect x="3" y="13" width="18" height="7" rx="2" /><path d="M7 7.5h.01M7 16.5h.01" />
  {:else if section === 'accounts'}
    <circle cx="12" cy="8" r="3.5" /><path d="M5 20c0-3.6 3.1-6 7-6s7 2.4 7 6" />
  {:else if section === 'providers'}
    <rect x="6.4" y="6.4" width="11.2" height="11.2" rx="2.2" /><path d="M9.9 2.9v3.5M14.1 2.9v3.5M9.9 17.6v3.5M14.1 17.6v3.5M2.9 9.9h3.5M2.9 14.1h3.5M17.6 9.9h3.5M17.6 14.1h3.5" />
  {:else if section === 'channels'}
    <path d="M4 5.5h16v10H9l-5 4z" />
  {:else if section === 'network'}
    <circle cx="12" cy="12" r="8.5" /><path d="M3.5 12h17M12 3.5c2.5 2.6 3.6 5.4 3.6 8.5s-1.1 5.9-3.6 8.5c-2.5-2.6-3.6-5.4-3.6-8.5s1.1-5.9 3.6-8.5z" />
  {:else if section === 'unattended'}
    <circle cx="12" cy="12" r="8.5" /><path d="M12 7.5V12l3 2" />
  {:else}
    <circle cx="6" cy="6" r="2" /><circle cx="6" cy="18" r="2" /><circle cx="18" cy="9" r="2" /><path d="M6 8v8M18 11c0 3-4 3-6 5" />
  {/if}
</svg>
