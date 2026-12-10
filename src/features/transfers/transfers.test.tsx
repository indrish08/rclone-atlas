import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { TooltipProvider } from '@/components/ui/tooltip'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { TransferPanel } from '@/features/transfers/TransferPanel'
import { TransfersButton } from '@/features/transfers/TransfersButton'
import { appendSample, MAX_SPEED_SAMPLES, mergeSamples } from '@/hooks/useTransfers'
import { useUiStore } from '@/stores/ui'
import type { ThroughputSample, TransferJob } from '@/types/ipc'

const h = vi.hoisted(() => ({
  listTransfers: vi.fn(),
  getSpeedHistory: vi.fn(),
  cancelTransfer: vi.fn(),
  retryTransfer: vi.fn(),
  clearFinished: vi.fn(),
  getHistory: vi.fn(),
  handlers: new Map<string, (p: unknown) => void>(),
}))

vi.mock('@/lib/ipc', async (orig) => {
  const { mockIpcModule } = await import('@/test/mockIpc')
  const m = mockIpcModule(await orig(), {
    listTransfers: h.listTransfers,
    getSpeedHistory: h.getSpeedHistory,
    cancelTransfer: h.cancelTransfer,
    retryTransfer: h.retryTransfer,
    clearFinishedTransfers: h.clearFinished,
    getTransferHistory: h.getHistory,
  })
  return {
    ...m,
    onEvent: vi.fn(async (name: string, fn: (p: unknown) => void) => {
      h.handlers.set(name, fn)
      return () => h.handlers.delete(name)
    }),
  }
})

const job = (over: Partial<TransferJob>): TransferJob => ({
  id: 'j1',
  kind: 'upload',
  source: { type: 'local', path: '/home/me/a.bin' },
  destination: { type: 'remote', location: { remote: 'gdrive', path: 'dest' } },
  label: 'a.bin',
  isDir: false,
  state: 'running',
  bytes: 512,
  totalBytes: 1024,
  speed: 2048,
  averageSpeed: 1024,
  etaSecs: null,
  elapsedMs: 4000,
  currentFile: null,
  filesDone: null,
  filesTotal: null,
  error: null,
  createdAt: 1,
  startedAt: 1,
  completedAt: null,
  retryable: true,
  ...over,
})

const sample = (at: number): ThroughputSample => ({
  at,
  uploadBps: at,
  downloadBps: 0,
  otherBps: 0,
  activeJobs: 1,
})

function wrap(ui: React.ReactNode) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <TooltipProvider>{ui}</TooltipProvider>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  vi.clearAllMocks()
  h.handlers.clear()
  h.getSpeedHistory.mockResolvedValue([])
  h.getHistory.mockResolvedValue([])
  h.cancelTransfer.mockResolvedValue(undefined)
  h.clearFinished.mockResolvedValue(undefined)
  useUiStore.setState({ transfersOpen: true })
})

describe('speed buffer', () => {
  it('stays bounded to 120 samples, oldest dropped, nothing invented', () => {
    let buf: ThroughputSample[] = []
    for (let i = 1; i <= 300; i++) buf = appendSample(buf, sample(i * 1000))
    expect(buf).toHaveLength(MAX_SPEED_SAMPLES)
    expect(buf[0]!.at).toBe(181_000)
    expect(buf.at(-1)!.at).toBe(300_000)
    // gaps are preserved as gaps
    expect(buf[1]!.at - buf[0]!.at).toBe(1000)
  })

  it('ignores duplicate timestamps and bounds merged seed history', () => {
    const buf = appendSample([sample(1)], sample(1))
    expect(buf).toHaveLength(1)
    const seed = Array.from({ length: 200 }, (_, i) => sample(i + 1))
    expect(mergeSamples(seed, [sample(500)])).toHaveLength(MAX_SPEED_SAMPLES)
  })
})

describe('TransferPanel', () => {
  it('renders job states, shows no ETA when null and no progress guess when total unknown', async () => {
    h.listTransfers.mockResolvedValue([
      job({ id: 'a', label: 'running.bin' }),
      job({ id: 'b', label: 'unknown.bin', totalBytes: null, bytes: 300 }),
      job({
        id: 'c',
        label: 'broken.bin',
        state: 'failed',
        error: { kind: 'transfer', message: 'quota exceeded', retryable: true },
      }),
      job({ id: 'd', label: 'done.bin', state: 'completed', bytes: 1024 }),
    ])
    wrap(<TransferPanel />)
    expect(await screen.findByText('running.bin')).toBeInTheDocument()
    expect(screen.queryByText(/ETA/)).not.toBeInTheDocument()
    expect(screen.getByText('quota exceeded')).toBeInTheDocument()
    expect(screen.getByText('Failed')).toBeInTheDocument()
    expect(screen.getByText('Completed')).toBeInTheDocument()
    expect(screen.queryByText(/paused/i)).not.toBeInTheDocument()

    const known = screen.getByLabelText('Progress of running.bin')
    expect(known).toHaveAttribute('aria-valuenow', '50')
    const unknown = within(screen.getByTestId('transfer-b')).getByRole('progressbar')
    expect(unknown).not.toHaveAttribute('aria-valuenow')
  })

  it('shows ETA only when provided', async () => {
    h.listTransfers.mockResolvedValue([job({ etaSecs: 75 })])
    wrap(<TransferPanel />)
    expect(await screen.findByText(/ETA 1:15/)).toBeInTheDocument()
  })

  it('cancels active and retries failed jobs through the api', async () => {
    h.retryTransfer.mockResolvedValue(job({ id: 'c2' }))
    h.listTransfers.mockResolvedValue([
      job({ id: 'a', label: 'running.bin' }),
      job({ id: 'c', label: 'broken.bin', state: 'failed' }),
      job({ id: 'x', label: 'old.bin', state: 'cancelled' }),
    ])
    wrap(<TransferPanel />)
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel running.bin' }))
    await waitFor(() => expect(h.cancelTransfer).toHaveBeenCalledWith('a'))
    fireEvent.click(screen.getByRole('button', { name: 'Retry broken.bin' }))
    await waitFor(() => expect(h.retryTransfer).toHaveBeenCalledWith('c'))
    expect(screen.getByRole('button', { name: 'Retry old.bin' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Retry running.bin' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Cancel broken.bin' })).not.toBeInTheDocument()
  })

  it('clears finished transfers and shows history on the History tab', async () => {
    h.listTransfers.mockResolvedValue([job({ state: 'completed' })])
    h.getHistory.mockResolvedValue([
      {
        id: 'h1',
        kind: 'copy',
        source: 'r:a',
        destination: 'r:b',
        state: 'completed',
        bytes: 10,
        createdAt: 1,
        startedAt: 1,
        completedAt: 2,
        error: null,
      },
    ])
    wrap(<TransferPanel />)
    await screen.findByText('a.bin')
    fireEvent.click(screen.getByRole('button', { name: 'Clear finished' }))
    await waitFor(() => expect(h.clearFinished).toHaveBeenCalled())
    fireEvent.click(screen.getByRole('tab', { name: 'History' }))
    expect(await screen.findByText('r:a → r:b')).toBeInTheDocument()
    expect(h.getHistory).toHaveBeenCalledWith(200)
  })

  it('applies live job events and stats samples', async () => {
    h.listTransfers.mockResolvedValue([])
    wrap(<TransferPanel />)
    await waitFor(() => expect(h.handlers.has('transfers:job')).toBe(true))
    await screen.findByText('No transfers.')
    act(() => h.handlers.get('transfers:job')!(job({ label: 'live.bin' })))
    expect(await screen.findByText('live.bin')).toBeInTheDocument()
    act(() => h.handlers.get('transfers:stats')!({ ...sample(1), downloadBps: 2048, uploadBps: 0 }))
    expect(await screen.findByLabelText('Current speed')).toHaveTextContent('2.0 KB/s')
  })

  it('unsubscribes on unmount', async () => {
    h.listTransfers.mockResolvedValue([])
    const { unmount } = wrap(<TransferPanel />)
    await waitFor(() => expect(h.handlers.size).toBe(2))
    unmount()
    expect(h.handlers.size).toBe(0)
  })
})

describe('TransfersButton', () => {
  it('shows the active count and toggles the panel', async () => {
    h.listTransfers.mockResolvedValue([
      job({ id: 'a' }),
      job({ id: 'b', state: 'queued' }),
      job({ id: 'c', state: 'completed' }),
    ])
    useUiStore.setState({ transfersOpen: false })
    wrap(<TransfersButton />)
    const btn = await screen.findByRole('button', { name: 'Transfers, 2 active' })
    expect(btn).toHaveTextContent('2')
    fireEvent.click(btn)
    expect(useUiStore.getState().transfersOpen).toBe(true)
  })
})
