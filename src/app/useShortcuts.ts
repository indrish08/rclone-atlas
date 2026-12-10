import { useEffect } from 'react'

import { useUiStore } from '@/stores/ui'

/** Global shortcuts owned by the shell: Ctrl/Cmd+B sidebar, Ctrl/Cmd+, settings. */
export function useShellShortcuts() {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return
      const ui = useUiStore.getState()
      if (e.key === 'b') {
        e.preventDefault()
        ui.setSidebarCollapsed(!ui.sidebarCollapsed)
      } else if (e.key === ',') {
        e.preventDefault()
        ui.openSettings()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])
}
