import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect } from 'react'

import { subscribeEvent } from '@/hooks/eventSubscription'
import { api } from '@/lib/ipc'
import type { Remote } from '@/types/ipc'

export const REMOTES_KEY = ['remotes'] as const

/** Remote list; kept current by `remotes:updated` events. */
export function useRemotes() {
  const client = useQueryClient()
  useEffect(
    () => subscribeEvent('remotes:updated', (remotes) => client.setQueryData<Remote[]>(REMOTES_KEY, remotes)),
    [client],
  )
  return useQuery({ queryKey: REMOTES_KEY, queryFn: api.listRemotes })
}
