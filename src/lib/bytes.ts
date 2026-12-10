import type { ByteCount } from '@/types/ipc'

/** Exact value as bigint (never lossy). */
export function toBigInt(v: ByteCount): bigint {
  return typeof v === 'number' ? BigInt(Math.trunc(v)) : BigInt(v)
}

/** Approximate number for sorting/charts. Exact up to 2^53-1. */
export function toApproxNumber(v: ByteCount | null | undefined): number {
  if (v === null || v === undefined) return -1
  return typeof v === 'number' ? v : Number(v)
}

const UNITS = ['B', 'KB', 'MB', 'GB', 'TB', 'PB', 'EB']

/** Human-readable size (base 1024). `null` → em dash. */
export function formatBytes(v: ByteCount | null | undefined, digits = 1): string {
  if (v === null || v === undefined) return '—'
  let n = toApproxNumber(v)
  if (n < 0) return '—'
  let i = 0
  while (n >= 1024 && i < UNITS.length - 1) {
    n /= 1024
    i++
  }
  return i === 0 ? `${n} B` : `${n.toFixed(n >= 100 ? 0 : digits)} ${UNITS[i]}`
}

export function formatSpeed(bps: number | null | undefined): string {
  if (bps === null || bps === undefined || !Number.isFinite(bps)) return '—'
  return `${formatBytes(Math.round(bps))}/s`
}
