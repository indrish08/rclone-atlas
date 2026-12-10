import { create } from 'zustand'

import type { RemotePath } from '@/types/ipc'

/** Internal copy/cut clipboard (remote locations only; never touches the OS clipboard). */
interface ClipboardState {
  mode: 'copy' | 'move'
  items: RemotePath[]
  set: (mode: 'copy' | 'move', items: RemotePath[]) => void
  clear: () => void
}

export const useClipboardStore = create<ClipboardState>((set) => ({
  mode: 'copy',
  items: [],
  set: (mode, items) => set({ mode, items }),
  clear: () => set({ items: [] }),
}))
