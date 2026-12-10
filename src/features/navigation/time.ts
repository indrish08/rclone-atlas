import type { DirectoryListing } from '@/types/ipc'

/** "just now", "3 min ago", "2 h ago", "5 d ago". */
export function relativeTime(ts: number, now: number = Date.now()): string {
  const secs = Math.max(0, Math.round((now - ts) / 1000))
  if (secs < 45) return 'just now'
  const mins = Math.round(secs / 60)
  if (mins < 60) return `${mins} min ago`
  const hours = Math.round(mins / 60)
  if (hours < 24) return `${hours} h ago`
  return `${Math.round(hours / 24)} d ago`
}

export function cacheStatusText(l: DirectoryListing, now = Date.now()): string {
  const updated = l.lastRefreshedAt !== null ? `Updated ${relativeTime(l.lastRefreshedAt, now)}` : null
  switch (l.state) {
    case 'fresh':
    case 'stale':
      return updated ?? 'Cached'
    case 'refreshing':
      return updated ? `Refreshing… (${updated.toLowerCase()})` : 'Loading…'
    case 'offlineCached':
      return 'Offline — cached'
    case 'refreshFailed':
      return l.lastRefreshedAt !== null ? 'Refresh failed — showing cached' : 'Refresh failed'
    case 'notIndexed':
      return 'Not loaded yet'
  }
}
