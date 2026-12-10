import type { Preferences } from '@/types/ipc'

export const MIN_CONCURRENCY = 1
export const MAX_CONCURRENCY = 8
const GIB = 1024 ** 3

export interface NumericFields {
  concurrency: string
  tempLimitGiB: string
  tempMaxAgeHours: string
}

export type FieldErrors = Partial<Record<keyof NumericFields, string>>

export function fieldsFromPreferences(p: Preferences): NumericFields {
  const limit = typeof p.tempLimitBytes === 'string' ? Number(p.tempLimitBytes) : p.tempLimitBytes
  return {
    concurrency: String(p.transferConcurrency),
    tempLimitGiB: String(Math.round((limit / GIB) * 100) / 100),
    tempMaxAgeHours: String(p.tempMaxAgeHours),
  }
}

export type NumericPatch = Partial<
  Pick<Preferences, 'transferConcurrency' | 'tempLimitBytes' | 'tempMaxAgeHours'>
>

/**
 * Validate the text fields. Only fields whose text differs from `base` are
 * validated and included in the patch, so untouched values are never rewritten
 * (e.g. a stored limit that is not a round GiB value).
 */
export function parseNumericFields(
  f: NumericFields,
  base?: NumericFields,
): { ok: true; patch: NumericPatch } | { ok: false; errors: FieldErrors } {
  const changed = (k: keyof NumericFields) => !base || f[k] !== base[k]
  const errors: FieldErrors = {}
  const patch: NumericPatch = {}
  if (changed('concurrency')) {
    const n = Number(f.concurrency)
    if (f.concurrency.trim() === '' || !Number.isInteger(n) || n < MIN_CONCURRENCY || n > MAX_CONCURRENCY) {
      errors.concurrency = `Enter a whole number from ${MIN_CONCURRENCY} to ${MAX_CONCURRENCY}.`
    } else patch.transferConcurrency = n
  }
  if (changed('tempLimitGiB')) {
    const gib = Number(f.tempLimitGiB)
    if (f.tempLimitGiB.trim() === '' || !Number.isFinite(gib) || gib < 0.1 || gib > 100_000) {
      errors.tempLimitGiB = 'Enter a size of at least 0.1 GiB.'
    } else patch.tempLimitBytes = Math.round(gib * GIB)
  }
  if (changed('tempMaxAgeHours')) {
    const h = Number(f.tempMaxAgeHours)
    if (f.tempMaxAgeHours.trim() === '' || !Number.isInteger(h) || h < 1 || h > 24 * 365) {
      errors.tempMaxAgeHours = 'Enter a whole number of hours from 1 to 8760.'
    } else patch.tempMaxAgeHours = h
  }
  if (Object.keys(errors).length) return { ok: false, errors }
  return { ok: true, patch }
}
