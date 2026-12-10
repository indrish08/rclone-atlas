import { useQuery } from '@tanstack/react-query'
import { useVirtualizer } from '@tanstack/react-virtual'
import { FileIcon, FolderIcon, XIcon } from 'lucide-react'
import { useEffect, useMemo, useRef, useState } from 'react'

import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import { locationOf, revealResult } from '@/features/search/reveal'
import { formatAgo, formatDateTime } from '@/features/search/format'
import { buildCacheQuery, hasActiveFilters, resolveScope } from '@/features/search/searchQuery'
import { useSearchStore, type ScopeChoice } from '@/features/search/searchStore'
import { useLiveSearch } from '@/features/search/useLiveSearch'
import { api, toErrorDto } from '@/lib/ipc'
import { formatBytes } from '@/lib/bytes'
import { parentOf, rootOf } from '@/lib/paths'
import { useActiveLocation, useTabsStore } from '@/stores/tabs'
import { useUiStore } from '@/stores/ui'
import type { EntryKindFilter, SearchResult } from '@/types/ipc'

const ROW_HEIGHT = 48

interface Row {
  result: SearchResult
  live: boolean
}

const rowKey = (r: SearchResult) => `${r.remote}:${r.entry.path}`

function dirOf(r: SearchResult): string {
  const parent = parentOf(locationOf(r)) ?? rootOf(r.remote)
  return `${parent.remote}:${parent.path}`
}

export function SearchPanel() {
  const open = useUiStore((s) => s.searchOpen)
  const setOpen = useUiStore((s) => s.setSearchOpen)
  const location = useActiveLocation()
  const search = useSearchStore()
  const live = useLiveSearch()

  const [confirmLive, setConfirmLive] = useState(false)
  const [openError, setOpenError] = useState<string | null>(null)
  const [dangerous, setDangerous] = useState<{ result: SearchResult; reason: string } | null>(null)

  const scopeChoice: ScopeChoice = !location && search.scope !== 'all' ? 'all' : search.scope
  const scope = resolveScope(scopeChoice, location)
  const text = search.text.trim()
  const filters = search
  const canSearch = text !== '' || hasActiveFilters(filters)
  const cacheQuery = buildCacheQuery(text, scope, filters)
  // Cache-only: typing never reaches `startLiveSearch`.
  const cached = useQuery({
    queryKey: ['search', 'cache', cacheQuery],
    queryFn: () => api.searchCache(cacheQuery),
    enabled: open && canSearch,
    placeholderData: (prev) => prev,
  })

  // A live run belongs to the exact scope + text it was started for. When the
  // panel closes or that query changes, cancel it (it burns provider quota)
  // and drop its results so they are never shown against another query.
  const signature = JSON.stringify([scope, text])
  const stale = live.signature !== null && live.signature !== signature
  const { running, cancel, reset } = live
  useEffect(() => {
    if (open && !stale) return
    if (running) void cancel()
    reset()
  }, [open, stale, running, cancel, reset])

  const rows: Row[] = useMemo(() => {
    const out: Row[] = (canSearch ? (cached.data ?? []) : []).map((result) => ({ result, live: false }))
    const seen = new Set(out.map((r) => rowKey(r.result)))
    for (const result of stale ? [] : live.results) {
      if (!seen.has(rowKey(result))) {
        seen.add(rowKey(result))
        out.push({ result, live: true })
      }
    }
    return out
  }, [cached.data, canSearch, live.results, stale])

  const scrollRef = useRef<HTMLDivElement>(null)
  // eslint-disable-next-line react-hooks/incompatible-library -- virtualizer functions are not passed to memoized children
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 8,
  })

  if (!open) return null

  const openFile = async (r: SearchResult, confirm: boolean) => {
    setOpenError(null)
    try {
      const res = await api.openRemoteFile(locationOf(r), confirm)
      if (res.status === 'needsConfirmation') setDangerous({ result: r, reason: res.reason })
    } catch (e) {
      setOpenError(toErrorDto(e).message)
    }
  }

  const scopeLabel =
    scope.type === 'directory'
      ? 'the current folder'
      : scope.type === 'remote'
        ? `"${scope.remote}"`
        : 'all remotes'

  return (
    <aside aria-label="Search" className="flex h-full min-h-0 w-full flex-col gap-2 p-3">
      <header className="flex items-center justify-between">
        <h2 className="text-sm font-semibold">Search</h2>
        <Button variant="ghost" size="icon" aria-label="Close search" onClick={() => setOpen(false)}>
          <XIcon />
        </Button>
      </header>

      <p className="rounded-md bg-muted px-2 py-1 text-xs text-muted-foreground">
        Searches previously opened folders only
      </p>

      <div className="flex flex-wrap items-end gap-2 text-xs">
        <label className="flex flex-col gap-1">
          Scope
          <Select value={scopeChoice} onValueChange={(v) => search.setScope(v as ScopeChoice)}>
            <SelectTrigger aria-label="Search scope" className="w-44">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="directory" disabled={!location}>
                Current folder
              </SelectItem>
              <SelectItem value="remote" disabled={!location}>
                Current remote
              </SelectItem>
              <SelectItem value="all">All indexed remotes</SelectItem>
            </SelectContent>
          </Select>
        </label>
        <label className="flex flex-col gap-1">
          Type
          <Select
            value={search.kind}
            onValueChange={(v) => search.setFilters({ kind: v as EntryKindFilter })}
          >
            <SelectTrigger aria-label="Entry type" className="w-32">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="any">Files and folders</SelectItem>
              <SelectItem value="files">Files</SelectItem>
              <SelectItem value="directories">Folders</SelectItem>
            </SelectContent>
          </Select>
        </label>
        <label className="flex flex-col gap-1">
          Extensions
          <Input
            aria-label="Extensions"
            placeholder="jpg, png"
            value={search.extensions}
            onChange={(e) => search.setFilters({ extensions: e.target.value })}
            className="w-28"
          />
        </label>
        <label className="flex flex-col gap-1">
          Min size (MB)
          <Input
            aria-label="Minimum size in MB"
            type="number"
            min={0}
            value={search.minSizeMb}
            onChange={(e) => search.setFilters({ minSizeMb: e.target.value })}
            className="w-24"
          />
        </label>
        <label className="flex flex-col gap-1">
          Max size (MB)
          <Input
            aria-label="Maximum size in MB"
            type="number"
            min={0}
            value={search.maxSizeMb}
            onChange={(e) => search.setFilters({ maxSizeMb: e.target.value })}
            className="w-24"
          />
        </label>
        <label className="flex flex-col gap-1">
          Modified after
          <Input
            aria-label="Modified after"
            type="date"
            value={search.modifiedAfter}
            onChange={(e) => search.setFilters({ modifiedAfter: e.target.value })}
            className="w-36"
          />
        </label>
        <label className="flex flex-col gap-1">
          Modified before
          <Input
            aria-label="Modified before"
            type="date"
            value={search.modifiedBefore}
            onChange={(e) => search.setFilters({ modifiedBefore: e.target.value })}
            className="w-36"
          />
        </label>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        {live.running ? (
          <>
            <span role="status" className="text-xs text-muted-foreground">
              Searching remote… {live.scanned} folder{live.scanned === 1 ? '' : 's'} scanned
            </span>
            <Button size="sm" variant="outline" onClick={() => void live.cancel()}>
              Cancel
            </Button>
          </>
        ) : (
          <Button
            size="sm"
            variant="outline"
            disabled={text === '' || live.starting}
            onClick={() => setConfirmLive(true)}
          >
            Search remote…
          </Button>
        )}
        {!live.running && live.hasRun && live.finished && (
          <span role="status" className="text-xs text-muted-foreground">
            {live.cancelled ? 'Remote search cancelled' : 'Remote search finished'} ({live.scanned} folders
            scanned)
          </span>
        )}
        {live.error && <span className="text-xs text-destructive">{live.error}</span>}
      </div>

      {cached.error && (
        <p className="text-xs text-destructive">Search failed: {toErrorDto(cached.error).message}</p>
      )}
      {openError && <p className="text-xs text-destructive">{openError}</p>}

      <div role="status" className="text-xs text-muted-foreground">
        {!canSearch
          ? 'Type in the search box to search cached folders.'
          : rows.length === 0 && !cached.isFetching
            ? 'No matches in cached folders.'
            : `${rows.length} result${rows.length === 1 ? '' : 's'}`}
      </div>

      <div ref={scrollRef} className="min-h-0 flex-1 overflow-auto" role="list" aria-label="Search results">
        <div style={{ height: virtualizer.getTotalSize(), position: 'relative' }}>
          {virtualizer.getVirtualItems().map((v) => {
            const { result, live: isLive } = rows[v.index]!
            const e = result.entry
            return (
              <div
                key={rowKey(result) + (isLive ? ':live' : '')}
                role="listitem"
                style={{
                  position: 'absolute',
                  top: 0,
                  left: 0,
                  width: '100%',
                  height: v.size,
                  transform: `translateY(${v.start}px)`,
                }}
                className="flex items-center gap-2 border-b border-border px-1"
              >
                {e.isDir ? (
                  <FolderIcon aria-hidden className="size-4 shrink-0 text-muted-foreground" />
                ) : (
                  <FileIcon aria-hidden className="size-4 shrink-0 text-muted-foreground" />
                )}
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-1.5 truncate text-[13px]">
                    <span className="truncate">{e.name}</span>
                    {isLive && (
                      <span className="rounded-sm bg-primary px-1 text-[10px] text-primary-foreground">
                        live
                      </span>
                    )}
                  </div>
                  <div
                    className="truncate text-xs text-muted-foreground"
                    title={`${result.remote}:${e.path}`}
                  >
                    {dirOf(result)}
                  </div>
                </div>
                <div className="w-36 shrink-0 text-right text-xs text-muted-foreground">
                  <div>
                    {e.isDir ? '—' : formatBytes(e.size)} · {formatDateTime(e.modTime)}
                  </div>
                  <div>{isLive ? 'found live' : `indexed ${formatAgo(result.indexedAt)}`}</div>
                </div>
                <Button
                  size="sm"
                  variant="ghost"
                  aria-label={`Show ${e.name} in its folder`}
                  onClick={() => revealResult(result)}
                >
                  Show in folder
                </Button>
                {e.isDir ? (
                  <Button
                    size="sm"
                    variant="ghost"
                    aria-label={`Open folder ${e.name}`}
                    onClick={() => useTabsStore.getState().openLocation(locationOf(result))}
                  >
                    Open
                  </Button>
                ) : (
                  <Button
                    size="sm"
                    variant="ghost"
                    aria-label={`Open file ${e.name}`}
                    onClick={() => void openFile(result, false)}
                  >
                    Open
                  </Button>
                )}
              </div>
            )
          })}
        </div>
      </div>

      <AlertDialog open={confirmLive} onOpenChange={setConfirmLive}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Search the remote?</AlertDialogTitle>
            <AlertDialogDescription>
              This lists folders on the remote recursively to look for &ldquo;{text}&rdquo; in {scopeLabel}.
              It may be slow and can use your provider&rsquo;s API quota. You can cancel it at any time.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Cancel</AlertDialogCancel>
            <AlertDialogAction onClick={() => void live.start(scope, text)}>Search remote</AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>

      <AlertDialog open={dangerous !== null} onOpenChange={(o) => !o && setDangerous(null)}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Open this file anyway?</AlertDialogTitle>
            <AlertDialogDescription>{dangerous?.reason}</AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Cancel</AlertDialogCancel>
            <AlertDialogAction
              destructive
              onClick={() => {
                if (dangerous) void openFile(dangerous.result, true)
                setDangerous(null)
              }}
            >
              Open anyway
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </aside>
  )
}
