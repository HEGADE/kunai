// Context usage uses the latest per-call token count. Native providers report a
// model-tagged capacity from their server's catalog; older servers and other
// routes retain conservative local fallbacks.

const WINDOWS: { family: string; window: number }[] = [
  { family: 'opus', window: 1_000_000 },
  { family: 'sonnet', window: 1_000_000 },
  { family: 'fable', window: 1_000_000 },
  { family: 'haiku', window: 200_000 },
  // Provider models (Codex / Grok) reached through the proxy. Their real windows
  // are smaller than Claude's, and the proxy slides the context to stay under them
  // (internal/cliproxy/codex/resilience.go), so the meter must divide by the real
  // window or a near-full provider session wrongly pins at 100%.
  { family: 'gpt', window: 272_000 },
  { family: 'codex', window: 272_000 },
  { family: 'grok', window: 256_000 },
  // GLM from z.ai talks to the CLI directly. Its models take 1M tokens, but the
  // CLI only packs that far when the model id carries the `[1m]` suffix z.ai
  // documents; a bare `glm-5.4` is compacted at the CLI's ordinary window, so
  // that is the honest denominator for it. The suffix is matched first.
  { family: 'glm', window: 200_000 },
]
const ONE_M_SUFFIX = '[1m]'
const DEFAULT_WINDOW = 200_000

// contextWindow returns the model's context-window size in tokens. Accepts an
// alias ("opus") or a full CLI id ("claude-opus-4-8").
export interface ReportedContextWindow { model: string; window: number }

export function contextWindow(model: string, reported?: ReportedContextWindow): number {
  if (reported?.model === model && Number.isSafeInteger(reported.window) && reported.window > 0) {
    return reported.window
  }
  const m = model.toLowerCase()
  if (m.endsWith(ONE_M_SUFFIX)) return 1_000_000
  return WINDOWS.find((w) => m.includes(w.family))?.window ?? DEFAULT_WINDOW
}

// formatTokens renders a token count compactly: 512, 27.9k, 432k, 1.0M.
export function formatTokens(n: number): string {
  if (n >= 1_000_000) return (n / 1_000_000).toFixed(1) + 'M'
  if (n >= 100_000) return Math.round(n / 1_000) + 'k'
  if (n >= 1_000) return (n / 1_000).toFixed(1) + 'k'
  return String(Math.round(n))
}

export interface ContextUsage {
  used: number
  window: number
  usedFrac: number // 0..1, clamped
  usedPct: number // 0..100
  freePct: number // 0..100
  label: string // "27.9k / 1.0M"
}

// contextUsage computes the meter's derived numbers for a token count + model.
export function contextUsage(tokens: number, model: string, reported?: ReportedContextWindow): ContextUsage {
  const window = contextWindow(model, reported)
  const used = Math.max(0, tokens)
  const usedFrac = window > 0 ? Math.min(1, used / window) : 0
  const usedPct = usedFrac * 100
  return {
    used,
    window,
    usedFrac,
    usedPct,
    freePct: Math.max(0, 100 - usedPct),
    label: `${formatTokens(used)} / ${formatTokens(window)}`,
  }
}
