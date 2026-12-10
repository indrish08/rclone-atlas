import { useEffect } from 'react'

const active = new Map<string, { refs: number; stop: () => void }>()

/**
 * Run `start` once per `key` across all mounted callers (reference counted).
 * `start` returns its cleanup, which runs when the last caller unmounts.
 */
export function useSingleton(key: string, start: () => () => void): void {
  useEffect(() => {
    let entry = active.get(key)
    if (!entry) {
      entry = { refs: 0, stop: start() }
      active.set(key, entry)
    }
    entry.refs++
    return () => {
      const e = active.get(key)
      if (!e) return
      e.refs--
      if (e.refs <= 0) {
        active.delete(key)
        e.stop()
      }
    }
    // `start` is intentionally excluded: only the first caller's closure is used.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key])
}
