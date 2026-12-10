import { open } from '@tauri-apps/plugin-dialog'
import { useCallback, useState } from 'react'

import { useOperationError } from '@/hooks/operationError'
import { api, toErrorDto } from '@/lib/ipc'
import { displayPath, parentOf } from '@/lib/paths'
import { useTabsStore } from '@/stores/tabs'
import type {
  ConflictInfo,
  ConflictPolicy,
  Endpoint,
  FileEntry,
  RemotePath,
  TransferKind,
  TransferRequest,
} from '@/types/ipc'

import { useClipboardStore } from './clipboard'

export type ExplorerDialog =
  | { type: 'delete'; entries: FileEntry[] }
  | { type: 'rename'; entry: FileEntry }
  | { type: 'newFolder' }
  | { type: 'conflict'; request: TransferRequest; conflicts: ConflictInfo[] }
  | { type: 'dangerous'; entry: FileEntry; reason: string }

const local = (path: string): Endpoint => ({ type: 'local', path })
const remote = (location: RemotePath): Endpoint => ({ type: 'remote', location })

function pathsOf(r: string | string[] | null): string[] {
  return r === null ? [] : Array.isArray(r) ? r : [r]
}

function isInside(dir: RemotePath, container: RemotePath): boolean {
  return (
    dir.remote === container.remote &&
    (dir.path === container.path || dir.path.startsWith(`${container.path}/`))
  )
}

/** Operations and dialog state for the explorer of `location`. */
export function useExplorerActions(location: RemotePath | null, selection: FileEntry[], refresh: () => void) {
  const [dialog, setDialog] = useState<ExplorerDialog | null>(null)
  const error = useOperationError((s) => s.error)
  const setError = useOperationError((s) => s.setError)
  const clipboard = useClipboardStore()

  const fail = useCallback((e: unknown) => setError(toErrorDto(e).message), [setError])
  const entryLocation = useCallback(
    (e: FileEntry): RemotePath => ({ remote: location!.remote, path: e.path }),
    [location],
  )

  const enqueue = useCallback(async (request: TransferRequest) => {
    await api.enqueueTransfer(request)
    if (request.kind === 'move') useClipboardStore.getState().clear()
  }, [])

  const startTransfer = useCallback(
    async (kind: TransferKind, sources: Endpoint[], destination: Endpoint) => {
      if (sources.length === 0) return
      setError(null)
      const request: TransferRequest = { kind, sources, destination, conflict: 'error' }
      try {
        const conflicts = await api.checkConflicts(request)
        if (conflicts.length > 0) {
          setDialog({ type: 'conflict', request, conflicts })
          return
        }
        await enqueue(request)
      } catch (e) {
        fail(e)
      }
    },
    [enqueue, fail, setError],
  )

  const resolveConflicts = useCallback(
    async (request: TransferRequest, policy: ConflictPolicy) => {
      setDialog(null)
      try {
        await enqueue({ ...request, conflict: policy })
      } catch (e) {
        fail(e)
      }
    },
    [enqueue, fail],
  )

  const upload = useCallback(
    async (paths: string[]) => {
      if (location) await startTransfer('upload', paths.map(local), remote(location))
    },
    [location, startTransfer],
  )

  const uploadFiles = useCallback(async () => {
    try {
      await upload(pathsOf(await open({ multiple: true, directory: false, title: 'Upload files' })))
    } catch (e) {
      fail(e)
    }
  }, [upload, fail])

  const uploadFolder = useCallback(async () => {
    try {
      await upload(pathsOf(await open({ multiple: true, directory: true, title: 'Upload folder' })))
    } catch (e) {
      fail(e)
    }
  }, [upload, fail])

  const download = useCallback(
    async (entries: FileEntry[] = selection) => {
      if (!location || entries.length === 0) return
      try {
        const [dir] = pathsOf(await open({ directory: true, multiple: false, title: 'Download to…' }))
        if (dir)
          await startTransfer(
            'download',
            entries.map((e) => remote(entryLocation(e))),
            local(dir),
          )
      } catch (e) {
        fail(e)
      }
    },
    [location, selection, entryLocation, startTransfer, fail],
  )

  const copy = useCallback(
    (entries: FileEntry[] = selection) => {
      if (location && entries.length) clipboard.set('copy', entries.map(entryLocation))
    },
    [location, selection, entryLocation, clipboard],
  )
  const cut = useCallback(
    (entries: FileEntry[] = selection) => {
      if (location && entries.length) clipboard.set('move', entries.map(entryLocation))
    },
    [location, selection, entryLocation, clipboard],
  )

  const paste = useCallback(async () => {
    if (!location) return
    const { items, mode } = useClipboardStore.getState()
    let sources = items
    if (mode === 'move') {
      // Moving an item into the folder it already lives in is a no-op.
      sources = sources.filter((s) => {
        const p = parentOf(s)
        return !(p && p.remote === location.remote && p.path === location.path)
      })
    }
    if (sources.some((s) => isInside(location, s))) {
      setError('A folder cannot be pasted into itself.')
      return
    }
    if (sources.length === 0) {
      if (mode === 'move') useClipboardStore.getState().clear()
      return
    }
    await startTransfer(mode, sources.map(remote), remote(location))
  }, [location, startTransfer, setError])

  const openEntry = useCallback(
    async (entry: FileEntry) => {
      if (!location) return
      const target = entryLocation(entry)
      if (entry.isDir) {
        useTabsStore.getState().openLocation(target)
        return
      }
      try {
        const res = await api.openRemoteFile(target, false)
        if (res.status === 'needsConfirmation') setDialog({ type: 'dangerous', entry, reason: res.reason })
      } catch (e) {
        fail(e)
      }
    },
    [location, entryLocation, fail],
  )

  const openInNewTab = useCallback(
    (entry: FileEntry) => {
      if (location && entry.isDir)
        useTabsStore.getState().openLocation(entryLocation(entry), { newTab: true })
    },
    [location, entryLocation],
  )

  const copyPath = useCallback(
    async (target: RemotePath | undefined = location ?? undefined) => {
      if (!target) return
      try {
        await navigator.clipboard.writeText(displayPath(target))
      } catch (e) {
        fail(e)
      }
    },
    [location, fail],
  )

  const addFavourite = useCallback(
    async (target: RemotePath | undefined = location ?? undefined) => {
      if (!target) return
      try {
        await api.addBookmark(
          target,
          target.path ? target.path.slice(target.path.lastIndexOf('/') + 1) : `${target.remote}:`,
        )
      } catch (e) {
        fail(e)
      }
    },
    [location, fail],
  )

  const requestDelete = useCallback(
    (entries: FileEntry[] = selection) => entries.length && setDialog({ type: 'delete', entries }),
    [selection],
  )
  const requestRename = useCallback(
    (entries: FileEntry[] = selection) =>
      entries.length === 1 && setDialog({ type: 'rename', entry: entries[0]! }),
    [selection],
  )

  return {
    dialog,
    setDialog,
    closeDialog: () => setDialog(null),
    error,
    clearError: () => setError(null),
    setError,
    entryLocation,
    upload,
    uploadFiles,
    uploadFolder,
    download,
    copy,
    cut,
    paste,
    resolveConflicts,
    openEntry,
    openInNewTab,
    copyPath,
    addFavourite,
    requestDelete,
    requestRename,
    newFolder: () => setDialog({ type: 'newFolder' }),
    refresh,
    hasClipboard: clipboard.items.length > 0,
  }
}
