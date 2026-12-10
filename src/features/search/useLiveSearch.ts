import { useCallback, useEffect, useRef, useState } from 'react'

import { subscribeEvent } from '@/hooks/eventSubscription'
import { api, toErrorDto } from '@/lib/ipc'
import type { LiveSearchEvent, SearchResult, SearchScope } from '@/types/ipc'

/** Upper bound on retained live results for the active run. */
export const MAX_LIVE_RESULTS = 5000

interface Run {
  id: string
  /** Query the run was started for (scope + text); results are only valid for it. */
  signature: string
  results: SearchResult[]
  scanned: number
  finished: boolean
  cancelled: boolean
  error: string | null
}

function applyEvent(run: Run, ev: LiveSearchEvent): Run {
  switch (ev.type) {
    case 'results':
      return { ...run, results: [...run.results, ...ev.results].slice(0, MAX_LIVE_RESULTS) }
    case 'progress':
      return { ...run, scanned: ev.directoriesScanned }
    case 'finished':
      return { ...run, finished: true, cancelled: ev.cancelled, error: ev.error ? ev.error.message : null }
  }
}

/**
 * Explicit, user-started remote search. Only the active run is kept. Events
 * that arrive before `startLiveSearch` resolves with its id are buffered and
 * replayed once the id is known.
 */
export function useLiveSearch() {
  const [run, setRun] = useState<Run | null>(null)
  const [starting, setStarting] = useState(false)
  const [startError, setStartError] = useState<string | null>(null)
  const activeId = useRef<string | null>(null)
  const early = useRef<LiveSearchEvent[]>([])

  useEffect(
    () =>
      subscribeEvent('search:live', (ev) => {
        if (activeId.current === null) {
          early.current.push(ev)
          return
        }
        if (ev.searchId !== activeId.current) return
        setRun((r) => (r && r.id === ev.searchId ? applyEvent(r, ev) : r))
      }),
    [],
  )

  const start = useCallback(async (scope: SearchScope, text: string) => {
    setStarting(true)
    setStartError(null)
    setRun(null)
    activeId.current = null
    early.current = []
    try {
      const id = await api.startLiveSearch(scope, text)
      let next: Run = {
        id,
        signature: JSON.stringify([scope, text]),
        results: [],
        scanned: 0,
        finished: false,
        cancelled: false,
        error: null,
      }
      for (const ev of early.current) if (ev.searchId === id) next = applyEvent(next, ev)
      early.current = []
      activeId.current = id
      setRun(next)
    } catch (e) {
      setStartError(toErrorDto(e).message)
    } finally {
      setStarting(false)
    }
  }, [])

  const cancel = useCallback(async () => {
    if (!activeId.current) return
    try {
      await api.cancelLiveSearch(activeId.current)
    } catch (e) {
      setStartError(toErrorDto(e).message)
    }
  }, [])

  /** Forget the active run (its late events are ignored). */
  const reset = useCallback(() => {
    activeId.current = null
    early.current = []
    setRun(null)
    setStartError(null)
  }, [])

  return {
    start,
    cancel,
    reset,
    starting,
    running: run !== null && !run.finished,
    signature: run?.signature ?? null,
    results: run?.results ?? [],
    scanned: run?.scanned ?? 0,
    finished: run?.finished ?? false,
    cancelled: run?.cancelled ?? false,
    error: startError ?? run?.error ?? null,
    hasRun: run !== null,
  }
}
