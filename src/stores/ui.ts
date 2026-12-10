// Owned by Worker 6. Shell-level transient UI state shared across features.
import { create } from 'zustand'

export type SettingsSection = 'general' | 'appearance' | 'cache' | 'transfers' | 'rclone'

const REDUCE_KEY = 'atlas.reduceTransparency'
const SIDEBAR_KEY = 'atlas.sidebarWidth'
export const SIDEBAR_MIN = 160
export const SIDEBAR_MAX = 400
export const SIDEBAR_DEFAULT = 220

function readBool(key: string): boolean {
  try {
    return localStorage.getItem(key) === 'true'
  } catch {
    return false
  }
}

function readSidebarWidth(): number {
  try {
    const n = Number(localStorage.getItem(SIDEBAR_KEY))
    if (Number.isFinite(n) && n >= SIDEBAR_MIN && n <= SIDEBAR_MAX) return n
  } catch {
    /* storage unavailable */
  }
  return SIDEBAR_DEFAULT
}

function write(key: string, value: string) {
  try {
    localStorage.setItem(key, value)
  } catch {
    /* storage unavailable: preference lasts for this run only */
  }
}

interface UiState {
  /** Appearance preference kept in localStorage (not in backend Preferences). */
  reduceTransparency: boolean
  setReduceTransparency: (v: boolean) => void
  sidebarCollapsed: boolean
  setSidebarCollapsed: (v: boolean) => void
  sidebarWidth: number
  setSidebarWidth: (w: number) => void
  settingsOpen: boolean
  settingsSection: SettingsSection
  openSettings: (section?: SettingsSection) => void
  closeSettings: () => void
  transfersOpen: boolean
  setTransfersOpen: (open: boolean) => void
  infoPanelOpen: boolean
  setInfoPanelOpen: (open: boolean) => void
  /** Search panel (cached/live results) visibility. Ctrl+F focuses the search box. */
  searchOpen: boolean
  setSearchOpen: (open: boolean) => void
}

export const useUiStore = create<UiState>((set) => ({
  reduceTransparency: readBool(REDUCE_KEY),
  setReduceTransparency: (reduceTransparency) => {
    write(REDUCE_KEY, String(reduceTransparency))
    set({ reduceTransparency })
  },
  sidebarCollapsed: false,
  setSidebarCollapsed: (sidebarCollapsed) => set({ sidebarCollapsed }),
  sidebarWidth: readSidebarWidth(),
  setSidebarWidth: (w) => {
    const sidebarWidth = Math.min(SIDEBAR_MAX, Math.max(SIDEBAR_MIN, Math.round(w)))
    write(SIDEBAR_KEY, String(sidebarWidth))
    set({ sidebarWidth })
  },
  settingsOpen: false,
  settingsSection: 'general',
  openSettings: (section) =>
    set((s) => ({ settingsOpen: true, settingsSection: section ?? s.settingsSection })),
  closeSettings: () => set({ settingsOpen: false }),
  transfersOpen: false,
  setTransfersOpen: (transfersOpen) => set({ transfersOpen }),
  infoPanelOpen: false,
  setInfoPanelOpen: (infoPanelOpen) => set({ infoPanelOpen }),
  searchOpen: false,
  setSearchOpen: (searchOpen) => set({ searchOpen }),
}))
