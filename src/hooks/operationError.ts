import { create } from 'zustand'

/** Last user-visible operation error; shown by the explorer's dismissible banner. */
interface OperationErrorState {
  error: string | null
  setError: (error: string | null) => void
}

export const useOperationError = create<OperationErrorState>((set) => ({
  error: null,
  setError: (error) => set({ error }),
}))
