import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useCallback, useEffect } from 'react'

import { api, onEvent, toErrorDto } from '@/lib/ipc'
import type { ErrorDto, SetupStatus } from '@/types/ipc'

export const SETUP_STATUS_KEY = ['setup-status'] as const

export interface UseSetupStatus {
  status: SetupStatus | undefined
  isLoading: boolean
  /** Failure to even query status (IPC error). */
  error: ErrorDto | null
  retry: () => Promise<SetupStatus>
  setRclonePath: (path: string | null) => Promise<SetupStatus>
  setRcloneConfigPath: (path: string | null) => Promise<SetupStatus>
  unlockConfig: (password: string) => Promise<SetupStatus>
}

/** Setup status from `get_setup_status`, kept live by `setup:status` events. */
export function useSetupStatus(): UseSetupStatus {
  const qc = useQueryClient()
  const query = useQuery({
    queryKey: SETUP_STATUS_KEY,
    queryFn: () => api.getSetupStatus(),
    staleTime: Infinity,
  })

  useEffect(() => {
    let disposed = false
    let unlisten: (() => void) | undefined
    void onEvent('setup:status', (s) => qc.setQueryData(SETUP_STATUS_KEY, s)).then((u) => {
      if (disposed) u()
      else unlisten = u
    })
    return () => {
      disposed = true
      unlisten?.()
    }
  }, [qc])

  const run = useCallback(
    async (fn: () => Promise<SetupStatus>) => {
      const next = await fn()
      qc.setQueryData(SETUP_STATUS_KEY, next)
      return next
    },
    [qc],
  )

  return {
    status: query.data,
    isLoading: query.isLoading,
    error: query.error ? toErrorDto(query.error) : null,
    retry: useCallback(() => run(() => api.retrySetup()), [run]),
    setRclonePath: useCallback((p: string | null) => run(() => api.setRclonePath(p)), [run]),
    setRcloneConfigPath: useCallback((p: string | null) => run(() => api.setRcloneConfigPath(p)), [run]),
    unlockConfig: useCallback((pw: string) => run(() => api.unlockConfig(pw)), [run]),
  }
}
