import { onEvent, type EventMap } from '@/lib/ipc'

/**
 * Subscribe to a backend event and return a synchronous cleanup function.
 * Safe when the cleanup runs before the (async) listener registration has
 * finished (React StrictMode mounts, unmounts and mounts again immediately).
 */
export function subscribeEvent<K extends keyof EventMap>(
  name: K,
  handler: (payload: EventMap[K]) => void,
): () => void {
  let cancelled = false
  let unlisten: (() => void) | null = null
  void onEvent(name, (payload) => {
    if (!cancelled) handler(payload)
  })
    .then((fn) => {
      if (cancelled) fn()
      else unlisten = fn
    })
    .catch(() => {
      /* event bridge unavailable (e.g. plain browser): UI keeps working from queries */
    })
  return () => {
    cancelled = true
    unlisten?.()
    unlisten = null
  }
}
