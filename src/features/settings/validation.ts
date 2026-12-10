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

/** Validate the text fields; returns either the parsed patch or per-field errors. */
export function parseNumericFields(
  f: NumericFields,
):
  | { ok: true; patch: Pick<Preferences, 'transferConcurrency' | 'tempLimitBytes' | 'tempMaxAgeHours'> }
  | { ok: false; errors: FieldErrors } {
  const errors: FieldErrors = {}
  const concurrency = Number(f.concurrency)
  if (
    f.concurrency.trim() === '' ||
    !Number.isInteger(concurrency) ||
    concurrency < MIN_CONCURRENCY ||
    concurrency > MAX_CONCURRENCY
  ) {
    errors.concurrency = `Enter a whole number from ${MIN_CONCURRENCY} to ${MAX_CONCURRENCY}.`
  }
  const gib = Number(f.tempLimitGiB)
  if (f.tempLimitGiB.trim() === '' || !Number.isFinite(gib) || gib < 0.1 || gib > 100_000) {
    errors.tempLimitGiB = 'Enter a size of at least 0.1 GiB.'
  }
  const hours = Number(f.tempMaxAgeHours)
  if (f.tempMaxAgeHours.trim() === '' || !Number.isInteger(hours) || hours < 1 || hours > 24 * 365) {
    errors.tempMaxAgeHours = 'Enter a whole number of hours from 1 to 8760.'
  }
  if (Object.keys(errors).length) return { ok: false, errors }
  return {
    ok: true,
    patch: {
      transferConcurrency: concurrency,
      tempLimitBytes: Math.round(gib * GIB),
      tempMaxAgeHours: hours,
    },
  }
}
