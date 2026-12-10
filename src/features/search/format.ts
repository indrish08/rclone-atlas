/** Short relative time ("3 minutes ago"). `null` → "never". */
export function formatAgo(at: number | null | undefined, now: number = Date.now()): string {
  if (at === null || at === undefined) return 'never'
  const secs = Math.max(0, Math.round((now - at) / 1000))
  if (secs < 45) return 'just now'
  const mins = Math.round(secs / 60)
  if (mins < 60) return `${mins} minute${mins === 1 ? '' : 's'} ago`
  const hours = Math.round(mins / 60)
  if (hours < 24) return `${hours} hour${hours === 1 ? '' : 's'} ago`
  const days = Math.round(hours / 24)
  return `${days} day${days === 1 ? '' : 's'} ago`
}

export function formatDateTime(at: number | null | undefined): string {
  if (at === null || at === undefined) return '—'
  return new Date(at).toLocaleString()
}
