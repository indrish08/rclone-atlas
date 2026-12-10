// Owned by Worker 5. CONTRACT: the exported names/signatures below are used by
// other features (bookmarks, search, remotes, shell). Worker 5 may extend the
// state but must keep these. Minimal working implementation for now.
import { create } from 'zustand'

import type { RemotePath } from '@/types/ipc'

export interface Tab {
  id: string
  /** `null` = no remote chosen yet (empty new tab). */
  location: RemotePath | null
  history: RemotePath[]
  historyIndex: number
}

export interface TabsState {
  tabs: Tab[]
  activeTabId: string
  /** Navigate the active tab, or open a new tab when `newTab`. */
  openLocation: (location: RemotePath, opts?: { newTab?: boolean }) => void
  newTab: (location?: RemotePath | null) => void
  closeTab: (id: string) => void
  setActiveTab: (id: string) => void
  back: () => void
  forward: () => void
  up: () => void
}

let counter = 0
const newId = () => `tab-${Date.now().toString(36)}-${(counter++).toString(36)}`

function makeTab(location: RemotePath | null): Tab {
  return { id: newId(), location, history: location ? [location] : [], historyIndex: location ? 0 : -1 }
}

const first = makeTab(null)

export const useTabsStore = create<TabsState>((set) => ({
  tabs: [first],
  activeTabId: first.id,
  openLocation: (location, opts) =>
    set((s) => {
      if (opts?.newTab) {
        const t = makeTab(location)
        return { tabs: [...s.tabs, t], activeTabId: t.id }
      }
      return {
        tabs: s.tabs.map((t) => {
          if (t.id !== s.activeTabId) return t
          const history = [...t.history.slice(0, t.historyIndex + 1), location]
          return { ...t, location, history, historyIndex: history.length - 1 }
        }),
      }
    }),
  newTab: (location = null) =>
    set((s) => {
      const t = makeTab(location)
      return { tabs: [...s.tabs, t], activeTabId: t.id }
    }),
  closeTab: (id) =>
    set((s) => {
      if (s.tabs.length === 1) return s
      const tabs = s.tabs.filter((t) => t.id !== id)
      return { tabs, activeTabId: s.activeTabId === id ? tabs[tabs.length - 1]!.id : s.activeTabId }
    }),
  setActiveTab: (activeTabId) => set({ activeTabId }),
  back: () => {},
  forward: () => {},
  up: () => {},
}))

export function useActiveTab(): Tab {
  return useTabsStore((s) => s.tabs.find((t) => t.id === s.activeTabId) ?? s.tabs[0]!)
}

export function useActiveLocation(): RemotePath | null {
  return useActiveTab().location
}
