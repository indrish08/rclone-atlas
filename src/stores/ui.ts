// Owned by Worker 6. Shell-level transient UI state shared across features.
import { create } from 'zustand'

export type SettingsSection = 'general' | 'appearance' | 'cache' | 'transfers' | 'rclone'

interface UiState {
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
  settingsOpen: false,
  settingsSection: 'general',
  openSettings: (section) => set((s) => ({ settingsOpen: true, settingsSection: section ?? s.settingsSection })),
  closeSettings: () => set({ settingsOpen: false }),
  transfersOpen: false,
  setTransfersOpen: (transfersOpen) => set({ transfersOpen }),
  infoPanelOpen: false,
  setInfoPanelOpen: (infoPanelOpen) => set({ infoPanelOpen }),
  searchOpen: false,
  setSearchOpen: (searchOpen) => set({ searchOpen }),
}))
