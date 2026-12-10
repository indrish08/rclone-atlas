// Owned by Worker 5. CONTRACT: the exported names/signatures of `Tab`,
// `TabsState` (existing members), `useTabsStore`, `useActiveTab` and
// `useActiveLocation` are used by other features (bookmarks, search, remotes,
// shell). New members may be added, existing ones must keep their shape.
import { create } from 'zustand'

import { parentOf, samePath } from '@/lib/paths'
import type { RemotePath, SessionState } from '@/types/ipc'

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
  /** Copy a tab (including its history) right after the original and activate it. */
  duplicateTab: (id: string) => void
  /** Activate the next (`1`) or previous (`-1`) tab, wrapping around. */
  cycleTab: (delta: 1 | -1) => void
  /** Replace all tabs from a saved session (no-op for an empty session). */
  restoreSession: (session: SessionState) => void
}

let counter = 0
const newId = () => `tab-${Date.now().toString(36)}-${(counter++).toString(36)}`

function makeTab(location: RemotePath | null): Tab {
  return { id: newId(), location, history: location ? [location] : [], historyIndex: location ? 0 : -1 }
}

function navigateTab(t: Tab, location: RemotePath): Tab {
  if (samePath(t.location, location)) return t
  const history = [...t.history.slice(0, t.historyIndex + 1), location]
  return { ...t, location, history, historyIndex: history.length - 1 }
}

/** Replace the active tab using `fn`; returns the same state when nothing changed. */
function updateActive(s: TabsState, fn: (t: Tab) => Tab): Partial<TabsState> {
  let changed = false
  const tabs = s.tabs.map((t) => {
    if (t.id !== s.activeTabId) return t
    const next = fn(t)
    if (next !== t) changed = true
    return next
  })
  return changed ? { tabs } : {}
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
      return updateActive(s, (t) => navigateTab(t, location))
    }),
  newTab: (location = null) =>
    set((s) => {
      const t = makeTab(location)
      return { tabs: [...s.tabs, t], activeTabId: t.id }
    }),
  closeTab: (id) =>
    set((s) => {
      if (s.tabs.length === 1) return s
      const idx = s.tabs.findIndex((t) => t.id === id)
      if (idx < 0) return s
      const tabs = s.tabs.filter((t) => t.id !== id)
      if (s.activeTabId !== id) return { tabs }
      return { tabs, activeTabId: tabs[Math.min(idx, tabs.length - 1)]!.id }
    }),
  setActiveTab: (activeTabId) => set((s) => (s.tabs.some((t) => t.id === activeTabId) ? { activeTabId } : s)),
  back: () =>
    set((s) =>
      updateActive(s, (t) => {
        if (t.historyIndex <= 0) return t
        const historyIndex = t.historyIndex - 1
        return { ...t, historyIndex, location: t.history[historyIndex]! }
      }),
    ),
  forward: () =>
    set((s) =>
      updateActive(s, (t) => {
        if (t.historyIndex >= t.history.length - 1) return t
        const historyIndex = t.historyIndex + 1
        return { ...t, historyIndex, location: t.history[historyIndex]! }
      }),
    ),
  up: () =>
    set((s) =>
      updateActive(s, (t) => {
        const parent = t.location ? parentOf(t.location) : null
        return parent ? navigateTab(t, parent) : t
      }),
    ),
  duplicateTab: (id) =>
    set((s) => {
      const idx = s.tabs.findIndex((t) => t.id === id)
      if (idx < 0) return s
      const src = s.tabs[idx]!
      const copy: Tab = { ...src, id: newId(), history: [...src.history] }
      const tabs = [...s.tabs.slice(0, idx + 1), copy, ...s.tabs.slice(idx + 1)]
      return { tabs, activeTabId: copy.id }
    }),
  cycleTab: (delta) =>
    set((s) => {
      if (s.tabs.length < 2) return s
      const idx = s.tabs.findIndex((t) => t.id === s.activeTabId)
      const next = (idx + delta + s.tabs.length) % s.tabs.length
      return { activeTabId: s.tabs[next]!.id }
    }),
  restoreSession: (session) =>
    set((s) => {
      if (session.tabs.length === 0) return s
      const tabs: Tab[] = session.tabs.map((t) => ({
        id: t.id,
        location: t.location,
        history: [t.location],
        historyIndex: 0,
      }))
      const active = tabs.find((t) => t.id === session.activeTabId) ?? tabs[0]!
      return { tabs, activeTabId: active.id }
    }),
}))

export function useActiveTab(): Tab {
  return useTabsStore((s) => s.tabs.find((t) => t.id === s.activeTabId) ?? s.tabs[0]!)
}

export function useActiveLocation(): RemotePath | null {
  return useActiveTab().location
}

export function canGoBack(t: Tab): boolean {
  return t.historyIndex > 0
}
export function canGoForward(t: Tab): boolean {
  return t.historyIndex < t.history.length - 1
}
export function canGoUp(t: Tab): boolean {
  return !!t.location && t.location.path !== ''
}

/** Snapshot suitable for `api.saveSession` (tabs without a location are not saved). */
export function toSessionState(s: Pick<TabsState, 'tabs' | 'activeTabId'>): SessionState {
  const tabs = s.tabs.flatMap((t) => (t.location ? [{ id: t.id, location: t.location }] : []))
  const active = tabs.find((t) => t.id === s.activeTabId)
  return { tabs, activeTabId: active ? active.id : null }
}
