import { formatAgo } from '@/features/search/format'
import type { Remote, RemoteStatus } from '@/types/ipc'

export const STATUS_LABEL: Record<RemoteStatus, string> = {
  online: 'Online',
  offline: 'Offline',
  error: 'Error',
  unknown: 'Not checked yet',
}

export const STATUS_DOT_CLASS: Record<RemoteStatus, string> = {
  online: 'bg-success',
  offline: 'bg-warning',
  error: 'bg-destructive',
  unknown: 'bg-muted-foreground/50',
}

/** Plain-text tooltip: status, last success and last error (never HTML). */
export function remoteStatusDescription(remote: Remote, now: number = Date.now()): string {
  const parts = [`${STATUS_LABEL[remote.status]}`]
  parts.push(
    `Last success: ${remote.lastSuccessAt === null ? 'never' : formatAgo(remote.lastSuccessAt, now)}`,
  )
  if (remote.lastError) parts.push(`Last error: ${remote.lastError.message}`)
  return parts.join('. ')
}
