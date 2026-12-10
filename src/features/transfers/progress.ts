import { toApproxNumber } from '@/lib/bytes'
import type { TransferJob } from '@/types/ipc'

/** Overall fraction 0..1 only when every active job has a known total. */
export function overallProgress(active: readonly TransferJob[]): number | null {
  if (active.length === 0) return null
  let done = 0
  let total = 0
  for (const j of active) {
    if (j.totalBytes === null) return null
    done += toApproxNumber(j.bytes)
    total += toApproxNumber(j.totalBytes)
  }
  return total > 0 ? Math.min(1, done / total) : null
}
