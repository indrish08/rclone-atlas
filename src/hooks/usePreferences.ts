import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useCallback } from 'react'

import { api, toErrorDto } from '@/lib/ipc'
import type { ErrorDto, Preferences } from '@/types/ipc'

export const PREFERENCES_KEY = ['preferences'] as const

export interface UsePreferences {
  /** Backend preferences; `undefined` until first load. */
  preferences: Preferences | undefined
  isLoading: boolean
  /** Load error (e.g. IPC failure). */
  error: ErrorDto | null
  /** Persist a full Preferences object. Rejects with an ErrorDto (e.g. validation). */
  save: (prefs: Preferences) => Promise<Preferences>
  /** Persist a partial change merged over the current preferences. */
  update: (patch: Partial<Preferences>) => Promise<Preferences>
  isSaving: boolean
}

export function usePreferences(): UsePreferences {
  const qc = useQueryClient()
  const query = useQuery({
    queryKey: PREFERENCES_KEY,
    queryFn: () => api.getPreferences(),
    staleTime: Infinity,
  })
  const mutation = useMutation({
    mutationFn: (prefs: Preferences) =>
      api.setPreferences(prefs).catch((e: unknown) => Promise.reject(toErrorDto(e))),
    onSuccess: (saved) => qc.setQueryData(PREFERENCES_KEY, saved),
  })
  const { mutateAsync } = mutation
  const current = query.data

  const save = useCallback((prefs: Preferences) => mutateAsync(prefs), [mutateAsync])
  const update = useCallback(
    async (patch: Partial<Preferences>) => {
      const base =
        current ?? (await qc.fetchQuery({ queryKey: PREFERENCES_KEY, queryFn: () => api.getPreferences() }))
      return mutateAsync({ ...base, ...patch } as Preferences)
    },
    [current, mutateAsync, qc],
  )

  return {
    preferences: current,
    isLoading: query.isLoading,
    error: query.error ? toErrorDto(query.error) : null,
    save,
    update,
    isSaving: mutation.isPending,
  }
}
