// Owned by Worker 5. CONTRACT: `useSelectedEntries` is consumed by the info
// panel (Worker 7). Selection is per active tab, keyed by entry path.
import { create } from 'zustand'

import type { FileEntry } from '@/types/ipc'

interface SelectionState {
  /** Entries currently selected in the active tab's file list. */
  selected: FileEntry[]
  setSelected: (entries: FileEntry[]) => void
  clear: () => void
}

export const useSelectionStore = create<SelectionState>((set) => ({
  selected: [],
  setSelected: (selected) => set({ selected }),
  clear: () => set((s) => (s.selected.length === 0 ? s : { selected: [] })),
}))

export function useSelectedEntries(): FileEntry[] {
  return useSelectionStore((s) => s.selected)
}
