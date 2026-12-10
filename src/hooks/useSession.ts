// Owned by Worker 5. Restores tabs on startup (when prefs.restoreTabs) and
// saves them (debounced). Rendered by `TabBar`; safe to call from several places.
import { useSingleton } from '@/hooks/singleton'
import { api, toErrorDto } from '@/lib/ipc'
import { toSessionState, useTabsStore } from '@/stores/tabs'

const SAVE_DEBOUNCE_MS = 500

export function useSessionPersistence(): void {
  useSingleton('session-persistence', () => {
    let disposed = false
    let ready = false
    let timer: ReturnType<typeof setTimeout> | undefined
    let lastSaved = JSON.stringify(toSessionState(useTabsStore.getState()))

    const save = () => {
      const session = toSessionState(useTabsStore.getState())
      const json = JSON.stringify(session)
      if (json === lastSaved) return
      lastSaved = json
      api
        .saveSession(session)
        .catch((e) => console.warn('Could not save tab session:', toErrorDto(e).message))
    }
    const unsubscribe = useTabsStore.subscribe(() => {
      if (!ready) return
      clearTimeout(timer)
      timer = setTimeout(save, SAVE_DEBOUNCE_MS)
    })

    void (async () => {
      try {
        const prefs = await api.getPreferences()
        if (prefs.restoreTabs && !disposed) {
          const session = await api.getSession()
          const s = useTabsStore.getState()
          const untouched = s.tabs.length === 1 && s.tabs[0]!.history.length === 0
          if (!disposed && untouched) {
            s.restoreSession(session)
            lastSaved = JSON.stringify(toSessionState(useTabsStore.getState()))
          }
        }
      } catch (e) {
        // Restoring is best effort; start with an empty tab.
        console.warn('Could not restore tab session:', toErrorDto(e).message)
      }
      ready = true
    })()

    return () => {
      disposed = true
      unsubscribe()
      if (timer) {
        clearTimeout(timer)
        save()
      }
    }
  })
}
