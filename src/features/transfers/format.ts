import type { Endpoint, TransferState } from '@/types/ipc'
import { displayPath } from '@/lib/paths'

export const STATE_LABEL: Record<TransferState, string> = {
  queued: 'Queued',
  starting: 'Starting',
  running: 'Running',
  completed: 'Completed',
  failed: 'Failed',
  cancelling: 'Cancelling',
  cancelled: 'Cancelled',
  interrupted: 'Interrupted',
}

export const RETRYABLE_STATES: ReadonlySet<TransferState> = new Set(['failed', 'interrupted', 'cancelled'])

export function formatEndpoint(e: Endpoint): string {
  return e.type === 'local' ? e.path : displayPath(e.location)
}

/** `m:ss` or `h:mm:ss`. */
export function formatDuration(totalSecs: number): string {
  const s = Math.max(0, Math.round(totalSecs))
  const h = Math.floor(s / 3600)
  const m = Math.floor((s % 3600) / 60)
  const sec = s % 60
  const ss = String(sec).padStart(2, '0')
  return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`
}
