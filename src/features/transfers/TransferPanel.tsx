import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import {
  ArrowDownIcon,
  ArrowRightIcon,
  ArrowUpIcon,
  CopyIcon,
  ExternalLinkIcon,
  MoveRightIcon,
  XIcon,
} from 'lucide-react'
import { useState } from 'react'

import { Button } from '@/components/ui/button'
import { Progress } from '@/components/ui/progress'
import { formatDateTime } from '@/features/search/format'
import { formatDuration, formatEndpoint, RETRYABLE_STATES, STATE_LABEL } from '@/features/transfers/format'
import { SpeedGraph } from '@/features/transfers/SpeedGraph'
import { isActiveState, TRANSFERS_KEY, useTransfers } from '@/hooks/useTransfers'
import { formatBytes, formatSpeed, toApproxNumber } from '@/lib/bytes'
import { api, toErrorDto } from '@/lib/ipc'
import { cn } from '@/lib/utils'
import { useUiStore } from '@/stores/ui'
import type { TransferJob, TransferKind } from '@/types/ipc'

const KIND_ICON: Record<TransferKind, typeof CopyIcon> = {
  upload: ArrowUpIcon,
  download: ArrowDownIcon,
  copy: CopyIcon,
  move: MoveRightIcon,
  open: ExternalLinkIcon,
}

/** Percent 0..100, or null when the total is unknown (never guessed). */
function percent(job: TransferJob): number | null {
  if (job.totalBytes === null) return null
  const total = toApproxNumber(job.totalBytes)
  if (total <= 0) return null
  return Math.min(100, (toApproxNumber(job.bytes) / total) * 100)
}

function JobRow({ job, onCancel, onRetry }: { job: TransferJob; onCancel: () => void; onRetry: () => void }) {
  const Icon = KIND_ICON[job.kind]
  const active = isActiveState(job.state)
  const pct = percent(job)
  const stats: string[] = []
  if (active || job.state === 'completed') {
    const bytes =
      job.totalBytes === null
        ? formatBytes(job.bytes)
        : `${formatBytes(job.bytes)} of ${formatBytes(job.totalBytes)}`
    stats.push(bytes)
  }
  if (job.state === 'running' && job.speed !== null) stats.push(formatSpeed(job.speed))
  if (job.averageSpeed !== null && (active || job.state === 'completed'))
    stats.push(`avg ${formatSpeed(job.averageSpeed)}`)
  if (job.elapsedMs !== null) stats.push(`elapsed ${formatDuration(job.elapsedMs / 1000)}`)
  if (job.etaSecs !== null && active) stats.push(`ETA ${formatDuration(job.etaSecs)}`)
  if (job.filesTotal !== null && job.filesDone !== null && job.isDir)
    stats.push(`${job.filesDone}/${job.filesTotal} files`)

  return (
    <li className="flex flex-col gap-1 border-b border-border px-1 py-2" data-testid={`transfer-${job.id}`}>
      <div className="flex items-center gap-2">
        <Icon aria-hidden className="size-4 shrink-0 text-muted-foreground" />
        <span className="min-w-0 flex-1 truncate text-[13px] font-medium" title={job.label}>
          {job.label}
        </span>
        <span
          className={cn(
            'text-xs',
            job.state === 'failed' && 'text-destructive',
            job.state === 'completed' && 'text-success',
            !['failed', 'completed'].includes(job.state) && 'text-muted-foreground',
          )}
        >
          {STATE_LABEL[job.state]}
        </span>
        {active && job.state !== 'cancelling' && (
          <Button size="sm" variant="outline" onClick={onCancel} aria-label={`Cancel ${job.label}`}>
            Cancel
          </Button>
        )}
        {RETRYABLE_STATES.has(job.state) && job.retryable && (
          <Button size="sm" variant="outline" onClick={onRetry} aria-label={`Retry ${job.label}`}>
            Retry
          </Button>
        )}
      </div>
      <div className="flex items-center gap-1 truncate text-xs text-muted-foreground">
        <span className="truncate" title={formatEndpoint(job.source)}>
          {formatEndpoint(job.source)}
        </span>
        <ArrowRightIcon aria-hidden className="size-3 shrink-0" />
        <span className="truncate" title={formatEndpoint(job.destination)}>
          {formatEndpoint(job.destination)}
        </span>
      </div>
      {(job.state === 'running' || job.state === 'starting') && (
        <Progress value={pct} aria-label={`Progress of ${job.label}`} />
      )}
      {stats.length > 0 && <div className="text-xs text-muted-foreground">{stats.join(' · ')}</div>}
      {active && job.currentFile && (
        <div className="truncate text-xs text-muted-foreground" title={job.currentFile}>
          {job.currentFile}
        </div>
      )}
      {job.error && (
        <div role="alert" className="text-xs text-destructive">
          {job.error.message}
        </div>
      )}
    </li>
  )
}

function History() {
  const { data, isLoading, error } = useQuery({
    queryKey: ['transfers', 'history'],
    queryFn: () => api.getTransferHistory(200),
    staleTime: 0,
  })
  if (isLoading) return <p className="text-xs text-muted-foreground">Loading history…</p>
  if (error) return <p className="text-xs text-destructive">{toErrorDto(error).message}</p>
  if (!data || data.length === 0)
    return <p className="text-xs text-muted-foreground">No transfer history yet.</p>
  return (
    <ul aria-label="Transfer history" className="flex flex-col">
      {data.map((h) => (
        <li key={h.id} className="flex flex-col gap-0.5 border-b border-border px-1 py-2 text-xs">
          <div className="flex items-center justify-between gap-2">
            <span className="min-w-0 truncate text-[13px]" title={`${h.source} → ${h.destination}`}>
              {h.source} → {h.destination}
            </span>
            <span className={cn(h.state === 'failed' ? 'text-destructive' : 'text-muted-foreground')}>
              {STATE_LABEL[h.state]}
            </span>
          </div>
          <div className="text-muted-foreground">
            {h.kind} · {formatBytes(h.bytes)} · {formatDateTime(h.completedAt ?? h.createdAt)}
          </div>
          {h.error && <div className="text-destructive">{h.error}</div>}
        </li>
      ))}
    </ul>
  )
}

export function TransferPanel() {
  const open = useUiStore((s) => s.transfersOpen)
  const setOpen = useUiStore((s) => s.setTransfersOpen)
  const { jobs, activeJobs, samples, latest } = useTransfers()
  const client = useQueryClient()
  const [tab, setTab] = useState<'current' | 'history'>('current')

  const refresh = () => client.invalidateQueries({ queryKey: TRANSFERS_KEY })
  const cancel = useMutation({ mutationFn: (id: string) => api.cancelTransfer(id), onSettled: refresh })
  const retry = useMutation({ mutationFn: (id: string) => api.retryTransfer(id), onSettled: refresh })
  const clear = useMutation({
    mutationFn: () => api.clearFinishedTransfers(),
    onSettled: () => {
      void refresh()
      void client.invalidateQueries({ queryKey: ['transfers', 'history'] })
    },
  })

  if (!open) return null

  const ordered = [...jobs].sort(
    (a, b) => Number(isActiveState(b.state)) - Number(isActiveState(a.state)) || b.createdAt - a.createdAt,
  )
  const hasFinished = jobs.some((j) => !isActiveState(j.state))
  const error = [cancel, retry, clear].map((m) => m.error).find(Boolean)

  return (
    <aside aria-label="Transfers" className="flex h-full min-h-0 w-full flex-col gap-2 p-3">
      <header className="flex items-center justify-between">
        <h2 className="text-sm font-semibold">Transfers</h2>
        <Button variant="ghost" size="icon" aria-label="Close transfers" onClick={() => setOpen(false)}>
          <XIcon />
        </Button>
      </header>

      <div className="rounded-lg bg-muted p-2">
        <div className="flex items-baseline justify-between text-xs text-muted-foreground">
          <span>
            {activeJobs.length} active transfer{activeJobs.length === 1 ? '' : 's'}
          </span>
          <span>
            <span className="text-primary">↓ {formatSpeed(latest?.downloadBps)}</span>{' '}
            <span className="text-success">↑ {formatSpeed(latest?.uploadBps)}</span>
          </span>
        </div>
        <div className="text-lg font-semibold tabular-nums" aria-label="Current speed">
          {latest ? formatSpeed(latest.downloadBps + latest.uploadBps + latest.otherBps) : '—'}
        </div>
        <SpeedGraph samples={samples} />
      </div>

      <div className="flex items-center gap-1" role="tablist" aria-label="Transfer views">
        {(['current', 'history'] as const).map((t) => (
          <Button
            key={t}
            role="tab"
            aria-selected={tab === t}
            size="sm"
            variant={tab === t ? 'secondary' : 'ghost'}
            onClick={() => setTab(t)}
          >
            {t === 'current' ? 'Transfers' : 'History'}
          </Button>
        ))}
        <span className="flex-1" />
        {tab === 'current' && (
          <Button
            size="sm"
            variant="ghost"
            disabled={!hasFinished || clear.isPending}
            onClick={() => clear.mutate()}
          >
            Clear finished
          </Button>
        )}
      </div>

      {error && <p className="text-xs text-destructive">{toErrorDto(error).message}</p>}

      <div className="min-h-0 flex-1 overflow-auto">
        {tab === 'history' ? (
          <History />
        ) : ordered.length === 0 ? (
          <p className="text-xs text-muted-foreground">No transfers.</p>
        ) : (
          <ul aria-label="Transfer list" className="flex flex-col">
            {ordered.map((job) => (
              <JobRow
                key={job.id}
                job={job}
                onCancel={() => cancel.mutate(job.id)}
                onRetry={() => retry.mutate(job.id)}
              />
            ))}
          </ul>
        )}
      </div>
    </aside>
  )
}
