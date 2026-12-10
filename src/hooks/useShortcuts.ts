// Owned by Worker 5. Global keyboard shortcuts. Never fires while typing in an
// input (except Escape) or while a dialog is open. Ctrl+F belongs to search.
import { useEffect, useRef } from 'react'

import { useAddressBarStore } from '@/features/navigation/addressBarStore'
import { useTabsStore } from '@/stores/tabs'

/** Explorer-level actions the view wires in; each is optional. */
export interface ShortcutHandlers {
  selectAll?: () => void
  clearSelection?: () => void
  rename?: () => void
  remove?: () => void
  refresh?: () => void
}

function isTyping(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  if (target.isContentEditable) return true
  const tag = target.tagName
  if (tag === 'TEXTAREA' || tag === 'SELECT') return true
  if (tag === 'INPUT') {
    const type = (target as HTMLInputElement).type
    return !['checkbox', 'radio', 'button', 'submit'].includes(type)
  }
  return false
}

function inDialog(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLElement && !!target.closest('[role="dialog"],[role="alertdialog"],[role="menu"]')
  )
}

export function useShortcuts(handlers: ShortcutHandlers = {}): void {
  const ref = useRef(handlers)
  useEffect(() => {
    ref.current = handlers
  })

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return
      const tabs = useTabsStore.getState()
      const h = ref.current
      const mod = e.ctrlKey || e.metaKey
      const typing = isTyping(e.target)
      const run = (fn: (() => void) | undefined) => {
        if (!fn) return
        e.preventDefault()
        fn()
      }

      if (e.key === 'Escape') {
        if (inDialog(e.target)) return
        if (useAddressBarStore.getState().editing) return // the field handles it
        // In the filter box Escape is handled by the box itself.
        if (!typing) run(h.clearSelection)
        return
      }
      if (typing || inDialog(e.target)) return

      if (mod && !e.altKey) {
        switch (e.key.toLowerCase()) {
          case 't':
            return run(() => tabs.newTab())
          case 'w':
            return run(() => tabs.closeTab(tabs.activeTabId))
          case 'tab':
            return run(() => tabs.cycleTab(e.shiftKey ? -1 : 1))
          case 'l':
            return run(() => useAddressBarStore.getState().startEditing())
          case 'a':
            return run(h.selectAll)
        }
        return
      }
      if (e.altKey && !mod) {
        if (e.key === 'ArrowLeft') return run(tabs.back)
        if (e.key === 'ArrowRight') return run(tabs.forward)
        if (e.key === 'ArrowUp') return run(tabs.up)
        return
      }
      if (e.shiftKey) return
      switch (e.key) {
        case 'F2':
          return run(h.rename)
        case 'F5':
          return run(h.refresh)
        case 'Delete':
          return run(h.remove)
        case 'Backspace':
          return run(tabs.up)
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [])
}
