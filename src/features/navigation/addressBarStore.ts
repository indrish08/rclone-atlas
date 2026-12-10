import { create } from 'zustand'

/** Whether the breadcrumb bar is currently an editable `remote:path` field (Ctrl+L). */
interface AddressBarState {
  editing: boolean
  startEditing: () => void
  stopEditing: () => void
}

export const useAddressBarStore = create<AddressBarState>((set) => ({
  editing: false,
  startEditing: () => set({ editing: true }),
  stopEditing: () => set({ editing: false }),
}))
