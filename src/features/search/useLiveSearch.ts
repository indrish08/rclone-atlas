import { useCallback, useEffect, useState } from 'react'

import { subscribeEvent } from '@/hooks/eventSubscription'
import { api, toErrorDto } from '@/lib/ipc'
import type { LiveSearchEvent, SearchResult, SearchScope } from '@/types/ipc'

interface Run {
  results: SearchResult[]
  scanned: number
  finished: boolean
  cancelled: boolean
  error: string | null
}

const EMPTY: Run = { results: [], scanned: 0, finished: false, cancelled: false, error: null }

function reduceRun(run: Run | undefined, ev: LiveSearchEvent): Run {
  const r = run ?? EMPTY
  switch (ev.type) {
    case 'results':
      return { ...r, results: [...r.results, ...ev.results] }
    case 'progress':
      return { ...r, scanned: ev.directoriesScanned }
    case 'finished':
      return { ...r, finished: true, cancelled: ev.cancelled, error: ev.error ? ev.error.message : null }
  }
}

/**
 * Explicit, user-started remote search. Events are accumulated per search id
 * (they can arrive before `startLiveSearch` resolves with the id).
 */
export function useLiveSearch() {
  const [runs, setRuns] = useState<Record<string, Run>>({})
  const [activeId, setActiveId] = useState<string | null>(null)
  const [starting, setStarting] = useState(false)
  const [startError, setStartError] = useState<string | null>(null)

  useEffect(
    () =>
      subscribeEvent('search:live', (ev) =>
        setRuns((prev) => ({ ...prev, [ev.searchId]: reduceRun(prev[ev.searchId], ev) })),
      ),
    [],
  )

  const run = activeId ? (runs[activeId] ?? EMPTY) : null
  const running = activeId !== null && !(run?.finished ?? false)

  const start = useCallback(async (scope: SearchScope, text: string) => {
    setStarting(true)
    setStartError(null)
    try {
      const id = await api.startLiveSearch(scope, text)
      setActiveId(id)
    } catch (e) {
      setStartError(toErrorDto(e).message)
    } finally {
      setStarting(false)
    }
  }, [])

  const cancel = useCallback(async () => {
    if (!activeId) return
    try {
      await api.cancelLiveSearch(activeId)
    } catch (e) {
      setStartError(toErrorDto(e).message)
    }
  }, [activeId])

  return {
    start,
    cancel,
    starting,
    running,
    results: run?.results ?? [],
    scanned: run?.scanned ?? 0,
    finished: run?.finished ?? false,
    cancelled: run?.cancelled ?? false,
    error: startError ?? run?.error ?? null,
    hasRun: activeId !== null,
  }
}
