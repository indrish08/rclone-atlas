// Owned by Worker 5. Cache-first directory listings via TanStack Query.
// The shell may call `useDirectoryEvents()` once; `useDirectory` also calls it
// (ref-counted singleton), so calling it is optional and always safe.
import { useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query'
import { useCallback } from 'react'

import { api, onEvent, toErrorDto } from '@/lib/ipc'
import type { DirectoryListing, DirectoryStatus, RemotePath } from '@/types/ipc'

import { useOperationError } from './operationError'
import { useSingleton } from './singleton'

export const dirKey = (loc: RemotePath) => ['dir', loc.remote, loc.path] as const

export function applyListing(qc: QueryClient, listing: DirectoryListing): void {
  qc.setQueryData<DirectoryListing>(dirKey(listing.location), (old) =>
    old && old.generation > listing.generation ? old : listing,
  )
}

/** Status updates keep the entries; ignored when we hold no listing for the directory. */
export function applyStatus(qc: QueryClient, status: DirectoryStatus): void {
  qc.setQueryData<DirectoryListing | undefined>(dirKey(status.location), (old) => {
    if (!old || old.generation > status.generation) return old
    return {
      ...old,
      state: status.state,
      lastRefreshedAt: status.lastRefreshedAt ?? old.lastRefreshedAt,
      generation: status.generation,
      error: status.error,
    }
  })
}

/** Subscribe (once, app-wide) to directory events and patch the query cache. */
export function useDirectoryEvents(): void {
  const qc = useQueryClient()
  useSingleton('directory-events', () => {
    let stopped = false
    const unlisteners: Array<() => void> = []
    const track = (p: Promise<() => void>) =>
      p.then((u) => (stopped ? u() : unlisteners.push(u))).catch(() => {})
    track(onEvent('directory:listing', (l) => applyListing(qc, l)))
    track(onEvent('directory:status', (s) => applyStatus(qc, s)))
    return () => {
      stopped = true
      unlisteners.forEach((u) => u())
    }
  })
}

export function useDirectory(location: RemotePath | null) {
  useDirectoryEvents()
  const qc = useQueryClient()
  return useQuery({
    queryKey: location ? dirKey(location) : ['dir', null],
    queryFn: async () => {
      const fetched = await api.getDirectory(location!)
      // An event may have delivered a newer listing while this call was in flight.
      const current = qc.getQueryData<DirectoryListing>(dirKey(location!))
      return current && current.generation > fetched.generation ? current : fetched
    },
    enabled: !!location,
    // Cache-first on the backend: revisiting a folder asks again (returns at once,
    // lets the backend revalidate if expired) while the old data stays on screen.
    refetchOnMount: 'always',
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
    staleTime: Infinity,
    retry: false,
  })
}

/** Ask the backend to revalidate; the result arrives through `directory:listing`. */
export function useRefreshDirectory() {
  const qc = useQueryClient()
  return useCallback(
    async (location: RemotePath) => {
      const before = qc.getQueryData<DirectoryListing>(dirKey(location))
      if (before) qc.setQueryData<DirectoryListing>(dirKey(location), { ...before, state: 'refreshing' })
      try {
        await api.refreshDirectory(location)
      } catch (e) {
        useOperationError.getState().setError(`Refresh failed: ${toErrorDto(e).message}`)
        // Never blank the listing: put the previous state back.
        if (before) qc.setQueryData<DirectoryListing>(dirKey(location), before)
      }
    },
    [qc],
  )
}
