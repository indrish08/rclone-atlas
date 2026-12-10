import type { CacheTtl } from '@/types/ipc'

export const TTL_PRESETS = [
  { value: '60', label: '1 minute', seconds: 60 },
  { value: '300', label: '5 minutes', seconds: 300 },
  { value: '900', label: '15 minutes (default)', seconds: 900 },
  { value: '1800', label: '30 minutes', seconds: 1800 },
  { value: '3600', label: '1 hour', seconds: 3600 },
] as const

export type TtlChoice = (typeof TTL_PRESETS)[number]['value'] | 'custom' | 'always' | 'manual'

export function ttlToChoice(ttl: CacheTtl): TtlChoice {
  if (ttl.mode === 'always') return 'always'
  if (ttl.mode === 'manual') return 'manual'
  return TTL_PRESETS.find((p) => p.seconds === ttl.seconds)?.value ?? 'custom'
}

export function choiceToTtl(choice: Exclude<TtlChoice, 'custom'>): CacheTtl {
  if (choice === 'always') return { mode: 'always' }
  if (choice === 'manual') return { mode: 'manual' }
  return { mode: 'after', seconds: Number(choice) }
}

/** Whole minutes >= 1, else null. */
export function parseCustomMinutes(raw: string): number | null {
  if (!/^\d+$/.test(raw.trim())) return null
  const n = Number(raw)
  return n >= 1 && n <= 60 * 24 * 365 ? n : null
}
