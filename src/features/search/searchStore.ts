import { create } from 'zustand'

import type { EntryKindFilter } from '@/types/ipc'

export type ScopeChoice = 'directory' | 'remote' | 'all'

export interface SearchFilters {
  kind: EntryKindFilter
  /** Raw user text: comma/space separated, with or without leading dots. */
  extensions: string
  /** Megabytes (raw input), empty = unbounded. */
  minSizeMb: string
  maxSizeMb: string
  /** `YYYY-MM-DD` (local), empty = unbounded. */
  modifiedAfter: string
  modifiedBefore: string
}

interface SearchState extends SearchFilters {
  /** Debounced text actually used for cache searches. */
  text: string
  scope: ScopeChoice
  setText: (text: string) => void
  setScope: (scope: ScopeChoice) => void
  setFilters: (patch: Partial<SearchFilters>) => void
}

export const DEFAULT_FILTERS: SearchFilters = {
  kind: 'any',
  extensions: '',
  minSizeMb: '',
  maxSizeMb: '',
  modifiedAfter: '',
  modifiedBefore: '',
}

export const useSearchStore = create<SearchState>((set) => ({
  ...DEFAULT_FILTERS,
  text: '',
  scope: 'directory',
  setText: (text) => set({ text }),
  setScope: (scope) => set({ scope }),
  setFilters: (patch) => set(patch),
}))
