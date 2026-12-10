import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  AlertCircle,
  Clipboard,
  Copy,
  ExternalLink,
  FileUp,
  FolderPlus,
  FolderUp,
  Search,
  Star,
  Trash2,
  X,
} from 'lucide-react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import { Button } from '@/components/ui/button'
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuShortcut,
  ContextMenuTrigger,
} from '@/components/ui/context-menu'
import { Input } from '@/components/ui/input'
import { Tooltip, TooltipProvider } from '@/components/ui/tooltip'
import { dirKey, useDirectory, useRefreshDirectory } from '@/hooks/useDirectory'
import { useOperationError } from '@/hooks/operationError'
import { useSessionPersistence } from '@/hooks/useSession'
import { useShortcuts } from '@/hooks/useShortcuts'
import { api, toErrorDto } from '@/lib/ipc'
import { parentOf, pathKey } from '@/lib/paths'
import { useSelectionStore } from '@/stores/selection'
import { useActiveTab } from '@/stores/tabs'
import type { DirectoryListing, FileEntry, RemotePath } from '@/types/ipc'

import { useClipboardStore } from './clipboard'
import { ExplorerDialogs } from './ExplorerDialogs'
import { FileList } from './FileList'
import {
  EMPTY_SELECTION,
  filterEntries,
  loadSort,
  loadWidths,
  pruneSelection,
  saveSort,
  saveWidths,
  selectAll,
  selectByClick,
  selectByKeyboard,
  sortEntries,
  type ColumnWidths,
  type SelectionModel,
  type SortKey,
  type SortState,
} from './model'
import { useExplorerActions } from './useExplorerActions'
import { useFileDrop } from './useFileDrop'

function Message({ children, role }: { children: React.ReactNode; role?: 'alert' | 'status' }) {
  return (
    <div
      role={role}
      className="flex flex-1 flex-col items-center justify-center gap-2 p-6 text-sm text-muted-foreground"
    >
      {children}
    </div>
  )
}

function Skeleton() {
  return (
    <div role="status" aria-label="Loading folder" className="flex-1 space-y-1.5 p-3">
      {Array.from({ length: 12 }, (_, i) => (
        <div
          key={i}
          className="h-4 animate-pulse rounded bg-muted"
          style={{ width: `${55 + ((i * 17) % 40)}%` }}
        />
      ))}
    </div>
  )
}

/** A listing we may show: it has (or had) real content. Never treat "no snapshot" as empty. */
function hasSnapshot(l: DirectoryListing): boolean {
  return l.lastRefreshedAt !== null || l.entries.length > 0 || l.state === 'fresh' || l.state === 'stale'
}

/** Selection for `location` built from entries (e.g. set by "Reveal in folder"). */
function modelFromEntries(entries: FileEntry[], location: RemotePath | null): SelectionModel {
  if (!location) return EMPTY_SELECTION
  const inHere = entries.filter((e) => {
    const parent = parentOf({ remote: location.remote, path: e.path })
    return parent?.path === location.path
  })
  if (inHere.length === 0) return EMPTY_SELECTION
  return { selected: new Set(inHere.map((e) => e.path)), anchor: inHere[0]!.path, focus: inHere[0]!.path }
}

function modelFromStore(location: RemotePath | null): SelectionModel {
  return modelFromEntries(useSelectionStore.getState().selected, location)
}

export function ExplorerView() {
  const tab = useActiveTab()
  // Remount per tab/location: selection and filter are per directory; sort and widths persist.
  return (
    <ExplorerPane key={`${tab.id}|${tab.location ? pathKey(tab.location) : ''}`} location={tab.location} />
  )
}

function ExplorerPane({ location }: { location: RemotePath | null }) {
  const qc = useQueryClient()
  useSessionPersistence()
  const dir = useDirectory(location)
  const refreshDirectory = useRefreshDirectory()
  const prefs = useQuery({
    queryKey: ['preferences'],
    queryFn: api.getPreferences,
    retry: false,
    staleTime: 60_000,
  })
  const showHidden = prefs.data?.showHidden ?? false
  const clipboard = useClipboardStore()

  const [sort, setSort] = useState<SortState>(loadSort)
  const [widths, setWidths] = useState<ColumnWidths>(loadWidths)
  const [filter, setFilter] = useState('')
  const [model, setModel] = useState<SelectionModel>(() => modelFromStore(location))
  const published = useRef<FileEntry[] | null>(null)
  const [retrying, setRetrying] = useState(false)
  const [retryError, setRetryError] = useState<string | null>(null)

  const listing = dir.data
  const all = useMemo(() => listing?.entries ?? [], [listing])
  const visible = useMemo(
    () => sortEntries(filterEntries(all, filter, showHidden), sort),
    [all, filter, showHidden, sort],
  )
  // Derived (not stored) so a refreshed listing keeps selection by path and drops vanished entries.
  const sel = useMemo(() => pruneSelection(model, all), [model, all])
  const selectedEntries = useMemo(() => all.filter((e) => sel.selected.has(e.path)), [all, sel])

  useEffect(() => {
    // Before the listing arrives the derived selection is empty; don't wipe a
    // selection made for this folder by someone else (e.g. search "Reveal").
    if (all.length === 0 && model.selected.size > 0) return
    published.current = selectedEntries
    useSelectionStore.getState().setSelected(selectedEntries)
  }, [selectedEntries, all, model])
  useEffect(() => {
    // Adopt selections set from outside (same-folder reveal).
    return useSelectionStore.subscribe((state) => {
      if (state.selected === published.current) return
      published.current = state.selected
      setModel(modelFromEntries(state.selected, location))
    })
  }, [location])
  useEffect(() => {
    useOperationError.getState().setError(null)
    return () => useSelectionStore.getState().clear()
  }, [])

  const refresh = useCallback(() => {
    if (location) void refreshDirectory(location)
  }, [location, refreshDirectory])

  const actions = useExplorerActions(location, selectedEntries, refresh)
  const dragging = useFileDrop(!!location, (paths) => void actions.upload(paths))

  useShortcuts({
    selectAll: () => setModel((m) => selectAll(visible, m)),
    clearSelection: () => setModel(EMPTY_SELECTION),
    rename: () => actions.requestRename(),
    remove: () => actions.requestDelete(),
    refresh,
  })

  const retry = async () => {
    if (!location) return
    setRetrying(true)
    setRetryError(null)
    try {
      qc.setQueryData(dirKey(location), await api.getDirectory(location, true))
    } catch (e) {
      setRetryError(toErrorDto(e).message)
    } finally {
      setRetrying(false)
    }
  }

  const onSort = (key: SortKey) => {
    const next: SortState =
      sort.key === key ? { key, dir: sort.dir === 'asc' ? 'desc' : 'asc' } : { key, dir: 'asc' }
    setSort(next)
    saveSort(next)
  }

  const cutPaths = useMemo(
    () =>
      new Set(
        clipboard.mode === 'move' && location
          ? clipboard.items.filter((i) => i.remote === location.remote).map((i) => i.path)
          : [],
      ),
    [clipboard.mode, clipboard.items, location],
  )

  if (!location) {
    return (
      <Message>
        <span>No remote chosen</span>
        <span className="text-xs">Select a remote in the sidebar to browse its files.</span>
      </Message>
    )
  }

  const single = selectedEntries.length === 1 ? selectedEntries[0]! : null
  const itemMode = selectedEntries.length > 0

  let body: React.ReactNode
  if (!listing) {
    body = dir.isError ? (
      <ErrorView
        message={toErrorDto(dir.error).message}
        onRetry={retry}
        retrying={retrying}
        extra={retryError}
      />
    ) : (
      <Skeleton />
    )
  } else if (!hasSnapshot(listing)) {
    const failed = listing.error || listing.state === 'refreshFailed' || listing.state === 'offlineCached'
    body = failed ? (
      <ErrorView
        message={listing.error?.message ?? 'The folder could not be loaded.'}
        onRetry={retry}
        retrying={retrying}
        extra={retryError}
      />
    ) : (
      <Skeleton />
    )
  } else if (all.length === 0) {
    body = <Message role="status">This folder is empty</Message>
  } else if (visible.length === 0) {
    body = <Message role="status">No items match the filter</Message>
  } else {
    body = (
      <FileList
        entries={visible}
        selected={sel.selected}
        focusPath={sel.focus}
        cutPaths={cutPaths}
        sort={sort}
        widths={widths}
        onSort={onSort}
        onResize={(key, w) => setWidths((cur) => ({ ...cur, [key]: w }))}
        onResizeCommit={() => saveWidths(widths)}
        onRowClick={(i, e) =>
          setModel(
            (m) => selectByClick(sel, visible, i, { ctrl: e.ctrlKey || e.metaKey, shift: e.shiftKey }) ?? m,
          )
        }
        onRowContextMenu={(i) => {
          const entry = visible[i]
          if (entry && !sel.selected.has(entry.path))
            setModel(selectByClick(sel, visible, i, { ctrl: false, shift: false }))
        }}
        onRowOpen={(i) => visible[i] && void actions.openEntry(visible[i])}
        onBackgroundClick={() => setModel(EMPTY_SELECTION)}
        onKeyNavigate={(i, shift) => setModel(selectByKeyboard(sel, visible, i, shift))}
        onEnter={() => {
          const target = visible.find((e) => e.path === sel.focus) ?? single
          if (target) void actions.openEntry(target)
        }}
      />
    )
  }

  const pasteItem = (
    <ContextMenuItem disabled={!actions.hasClipboard} onSelect={() => void actions.paste()}>
      <Clipboard /> Paste into here
    </ContextMenuItem>
  )

  return (
    <TooltipProvider>
      <div className="relative flex min-h-0 flex-1 flex-col">
        <div className="flex h-9 shrink-0 items-center gap-1 border-b border-border px-2">
          <div className="relative w-56">
            <Search className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <Input
              aria-label="Filter this folder"
              placeholder="Filter this folder"
              className="h-7 pl-7 text-xs"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Escape') {
                  e.stopPropagation()
                  setFilter('')
                }
              }}
            />
          </div>
          <div className="ml-auto flex items-center gap-0.5">
            <Tooltip label="New folder">
              <Button variant="ghost" size="sm" onClick={actions.newFolder}>
                <FolderPlus /> New Folder
              </Button>
            </Tooltip>
            <Tooltip label="Upload files…">
              <Button variant="ghost" size="sm" onClick={() => void actions.uploadFiles()}>
                <FileUp /> Upload Files
              </Button>
            </Tooltip>
            <Tooltip label="Upload a folder…">
              <Button variant="ghost" size="sm" onClick={() => void actions.uploadFolder()}>
                <FolderUp /> Upload Folder
              </Button>
            </Tooltip>
          </div>
        </div>

        {actions.error && (
          <div
            role="alert"
            className="flex items-center gap-2 border-b border-border bg-destructive/10 px-3 py-1.5 text-xs text-destructive"
          >
            <AlertCircle className="size-4 shrink-0" />
            <span className="min-w-0 flex-1 truncate">{actions.error}</span>
            <button type="button" aria-label="Dismiss error" onClick={actions.clearError}>
              <X className="size-3.5" />
            </button>
          </div>
        )}

        <ContextMenu>
          <ContextMenuTrigger asChild>
            <div
              className="relative flex min-h-0 flex-1 flex-col"
              onContextMenuCapture={(e) => {
                if (!(e.target as HTMLElement).closest('[role="option"]')) setModel(EMPTY_SELECTION)
              }}
            >
              {body}
              {dragging && (
                <div className="pointer-events-none absolute inset-0 flex items-center justify-center bg-primary/10 ring-2 ring-primary ring-inset">
                  <span className="rounded-md bg-primary px-3 py-1.5 text-sm text-primary-foreground">
                    Drop to upload to{' '}
                    {location.path
                      ? location.path.slice(location.path.lastIndexOf('/') + 1)
                      : `${location.remote}:`}
                  </span>
                </div>
              )}
            </div>
          </ContextMenuTrigger>
          <ContextMenuContent>
            {itemMode ? (
              <>
                {single && (
                  <ContextMenuItem onSelect={() => void actions.openEntry(single)}>
                    <ExternalLink /> Open
                    <ContextMenuShortcut>Enter</ContextMenuShortcut>
                  </ContextMenuItem>
                )}
                {single?.isDir && (
                  <ContextMenuItem onSelect={() => actions.openInNewTab(single)}>
                    Open in New Tab
                  </ContextMenuItem>
                )}
                <ContextMenuSeparator />
                <ContextMenuItem onSelect={() => void actions.download()}>Download…</ContextMenuItem>
                <ContextMenuItem onSelect={() => actions.copy()}>
                  <Copy /> Copy
                </ContextMenuItem>
                <ContextMenuItem onSelect={() => actions.cut()}>Cut (Move)</ContextMenuItem>
                {pasteItem}
                <ContextMenuSeparator />
                {single && (
                  <ContextMenuItem onSelect={() => actions.requestRename()}>
                    Rename
                    <ContextMenuShortcut>F2</ContextMenuShortcut>
                  </ContextMenuItem>
                )}
                <ContextMenuItem destructive onSelect={() => actions.requestDelete()}>
                  <Trash2 /> Delete…
                  <ContextMenuShortcut>Del</ContextMenuShortcut>
                </ContextMenuItem>
                {single && (
                  <>
                    <ContextMenuSeparator />
                    <ContextMenuItem onSelect={() => void actions.copyPath(actions.entryLocation(single))}>
                      Copy Path
                    </ContextMenuItem>
                    {single.isDir && (
                      <ContextMenuItem
                        onSelect={() => void actions.addFavourite(actions.entryLocation(single))}
                      >
                        <Star /> Add to Favourites
                      </ContextMenuItem>
                    )}
                  </>
                )}
              </>
            ) : (
              <>
                <ContextMenuItem onSelect={actions.newFolder}>
                  <FolderPlus /> New Folder
                </ContextMenuItem>
                {pasteItem}
                <ContextMenuSeparator />
                <ContextMenuItem onSelect={() => void actions.uploadFiles()}>
                  <FileUp /> Upload Files…
                </ContextMenuItem>
                <ContextMenuItem onSelect={() => void actions.uploadFolder()}>
                  <FolderUp /> Upload Folder…
                </ContextMenuItem>
                <ContextMenuSeparator />
                <ContextMenuItem onSelect={() => void actions.copyPath()}>Copy Path</ContextMenuItem>
                <ContextMenuItem onSelect={() => void actions.addFavourite()}>
                  <Star /> Add to Favourites
                </ContextMenuItem>
                <ContextMenuItem onSelect={refresh}>
                  Refresh
                  <ContextMenuShortcut>F5</ContextMenuShortcut>
                </ContextMenuItem>
              </>
            )}
          </ContextMenuContent>
        </ContextMenu>

        <ExplorerDialogs
          location={location}
          dialog={actions.dialog}
          onClose={actions.closeDialog}
          onChanged={refresh}
          onResolveConflicts={(req, policy) => void actions.resolveConflicts(req, policy)}
          onConfirmOpen={(entry) => {
            api
              .openRemoteFile(actions.entryLocation(entry), true)
              .catch((e) => actions.setError(toErrorDto(e).message))
          }}
        />
      </div>
    </TooltipProvider>
  )
}

function ErrorView({
  message,
  onRetry,
  retrying,
  extra,
}: {
  message: string
  onRetry: () => void
  retrying: boolean
  extra: string | null
}) {
  return (
    <Message role="alert">
      <AlertCircle className="size-6 text-destructive" />
      <span className="text-foreground">Couldn’t load this folder</span>
      <span className="max-w-md text-center text-xs">{extra ?? message}</span>
      <Button variant="outline" onClick={onRetry} disabled={retrying}>
        Retry
      </Button>
    </Message>
  )
}
