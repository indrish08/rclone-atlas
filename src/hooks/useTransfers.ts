import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useMemo } from 'react'

import { subscribeEvent } from '@/hooks/eventSubscription'
import { api } from '@/lib/ipc'
import type { ThroughputSample, TransferJob, TransferState } from '@/types/ipc'

/** Maximum number of throughput samples kept for the speed graph. */
export const MAX_SPEED_SAMPLES = 120

export const TRANSFERS_KEY = ['transfers', 'jobs'] as const
export const SPEED_KEY = ['transfers', 'speed'] as const

const ACTIVE: ReadonlySet<TransferState> = new Set(['queued', 'starting', 'running', 'cancelling'])
export const isActiveState = (s: TransferState) => ACTIVE.has(s)

/**
 * Append a sample keeping the buffer ordered, de-duplicated by timestamp and
 * bounded to `max` (oldest dropped). Values are stored exactly as received.
 */
export function appendSample(
  buffer: readonly ThroughputSample[],
  sample: ThroughputSample,
  max = MAX_SPEED_SAMPLES,
): ThroughputSample[] {
  const last = buffer[buffer.length - 1]
  if (last && last.at === sample.at) return buffer.slice(-max)
  const next = !last || sample.at > last.at ? [...buffer, sample] : mergeSamples(buffer, [sample])
  return next.length > max ? next.slice(next.length - max) : next
}

/** Merge two sample lists by timestamp (no invented values), bounded. */
export function mergeSamples(
  a: readonly ThroughputSample[],
  b: readonly ThroughputSample[],
  max = MAX_SPEED_SAMPLES,
): ThroughputSample[] {
  const byTime = new Map<number, ThroughputSample>()
  for (const s of a) byTime.set(s.at, s)
  for (const s of b) byTime.set(s.at, s)
  const all = [...byTime.values()].sort((x, y) => x.at - y.at)
  return all.length > max ? all.slice(all.length - max) : all
}

function upsertJob(jobs: TransferJob[] | undefined, job: TransferJob): TransferJob[] {
  if (!jobs) return [job]
  const i = jobs.findIndex((j) => j.id === job.id)
  if (i < 0) return [...jobs, job]
  const next = jobs.slice()
  next[i] = job
  return next
}

/** Transfer jobs (list + `transfers:job` events) and the bounded speed buffer. */
export function useTransfers() {
  const client = useQueryClient()

  useEffect(() => {
    const offJob = subscribeEvent('transfers:job', (job) =>
      client.setQueryData<TransferJob[]>(TRANSFERS_KEY, (jobs) => upsertJob(jobs, job)),
    )
    const offStats = subscribeEvent('transfers:stats', (sample) =>
      client.setQueryData<ThroughputSample[]>(SPEED_KEY, (buf) => appendSample(buf ?? [], sample)),
    )
    return () => {
      offJob()
      offStats()
    }
  }, [client])

  const jobsQuery = useQuery({ queryKey: TRANSFERS_KEY, queryFn: api.listTransfers })
  const speedQuery = useQuery({
    queryKey: SPEED_KEY,
    queryFn: async () => {
      const history = await api.getSpeedHistory()
      // Samples that arrived by event while the history was loading are kept.
      return mergeSamples(history, client.getQueryData<ThroughputSample[]>(SPEED_KEY) ?? [])
    },
    staleTime: Infinity,
  })

  const jobs = jobsQuery.data
  const samples = speedQuery.data
  return useMemo(() => {
    const all = jobs ?? []
    return {
      jobs: all,
      activeJobs: all.filter((j) => isActiveState(j.state)),
      samples: samples ?? [],
      latest: samples && samples.length > 0 ? samples[samples.length - 1]! : null,
      isLoading: jobsQuery.isLoading,
      error: jobsQuery.error,
    }
  }, [jobs, samples, jobsQuery.isLoading, jobsQuery.error])
}
