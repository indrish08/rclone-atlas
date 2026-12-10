import { parentOf, rootOf } from '@/lib/paths'
import { useSelectionStore } from '@/stores/selection'
import { useTabsStore } from '@/stores/tabs'
import type { RemotePath, SearchResult } from '@/types/ipc'

export const locationOf = (r: SearchResult): RemotePath => ({ remote: r.remote, path: r.entry.path })

/** Navigate to the folder containing the result and select it there. */
export function revealResult(r: SearchResult) {
  const parent = parentOf(locationOf(r)) ?? rootOf(r.remote)
  useTabsStore.getState().openLocation(parent)
  useSelectionStore.getState().setSelected([r.entry])
}
