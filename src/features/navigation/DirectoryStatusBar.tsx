import { useEffect, useState } from 'react'

import { useDirectory } from '@/hooks/useDirectory'
import { formatBytes, toApproxNumber } from '@/lib/bytes'
import { cn } from '@/lib/utils'
import { useActiveLocation } from '@/stores/tabs'
import { useSelectedEntries } from '@/stores/selection'
import type { CacheState } from '@/types/ipc'

import { cacheStatusText } from './time'

const DOT: Record<CacheState, string> = {
  fresh: 'bg-success',
  stale: 'bg-warning',
  refreshing: 'bg-primary animate-pulse',
  notIndexed: 'bg-muted-foreground',
  offlineCached: 'bg-warning',
  refreshFailed: 'bg-destructive',
}

export function DirectoryStatusBar() {
  const location = useActiveLocation()
  const { data } = useDirectory(location)
  const selected = useSelectedEntries()
  const [now, setNow] = useState(() => Date.now())

  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), 30_000)
    return () => clearInterval(id)
  }, [])

  const count = data?.entries.length ?? 0
  const selectedFiles = selected.filter((e) => !e.isDir)
  const selectedSize = selectedFiles.reduce((sum, e) => sum + Math.max(0, toApproxNumber(e.size)), 0)
  const anyUnknownSize = selectedFiles.some((e) => e.size === null)

  return (
    <div
      role="status"
      className="flex h-6 items-center gap-3 border-t border-border bg-background px-3 text-xs text-muted-foreground"
    >
      {location && data ? (
        <>
          <span>{count === 1 ? '1 item' : `${count} items`}</span>
          {selected.length > 0 && (
            <span>
              {selected.length} selected
              {selectedFiles.length > 0 && ` · ${anyUnknownSize ? '≥ ' : ''}${formatBytes(selectedSize)}`}
            </span>
          )}
          <span className="ml-auto flex items-center gap-1.5" title={data.error?.message}>
            <span className={cn('size-1.5 rounded-full', DOT[data.state])} aria-hidden />
            {cacheStatusText(data, now)}
          </span>
        </>
      ) : (
        <span>{location ? 'Loading…' : 'No folder open'}</span>
      )}
    </div>
  )
}
