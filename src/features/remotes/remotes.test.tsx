import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { TooltipProvider } from '@/components/ui/tooltip'
import { remoteStatusDescription } from '@/features/remotes/remoteStatus'
import { RemotesSection } from '@/features/remotes/RemotesSection'
import { useTabsStore } from '@/stores/tabs'
import type { Remote } from '@/types/ipc'

const h = vi.hoisted(() => ({
  listRemotes: vi.fn(),
  addBookmark: vi.fn(),
  handlers: new Map<string, (p: unknown) => void>(),
}))

vi.mock('@/lib/ipc', async (orig) => {
  const { mockIpcModule } = await import('@/test/mockIpc')
  const m = mockIpcModule(await orig(), { listRemotes: h.listRemotes, addBookmark: h.addBookmark })
  return {
    ...m,
    onEvent: vi.fn(async (name: string, fn: (p: unknown) => void) => {
      h.handlers.set(name, fn)
      return () => h.handlers.delete(name)
    }),
  }
})

const remote = (name: string, over: Partial<Remote> = {}): Remote => ({
  name,
  backendType: 'drive',
  status: 'online',
  lastSuccessAt: null,
  lastError: null,
  hasCache: false,
  capabilities: null,
  ...over,
})

function setup() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <TooltipProvider>
        <RemotesSection />
      </TooltipProvider>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  vi.clearAllMocks()
  h.handlers.clear()
})

describe('remote status', () => {
  it('describes status, last success and last error as plain text', () => {
    const now = 10_000_000
    const text = remoteStatusDescription(
      remote('x', {
        status: 'error',
        lastSuccessAt: now - 120_000,
        lastError: { kind: 'authFailed', message: '<b>token expired</b>', retryable: false },
      }),
      now,
    )
    expect(text).toBe('Error. Last success: 2 minutes ago. Last error: <b>token expired</b>')
    expect(remoteStatusDescription(remote('y', { status: 'unknown' }), now)).toBe(
      'Not checked yet. Last success: never',
    )
  })
})

describe('RemotesSection', () => {
  it('renders a status dot per remote and follows remotes:updated', async () => {
    h.listRemotes.mockResolvedValue([
      remote('gdrive'),
      remote('nas', { status: 'offline', backendType: 'sftp' }),
    ])
    setup()
    const dots = await screen.findAllByRole('img', { name: /Status:/ })
    expect(dots.map((d) => d.getAttribute('data-status'))).toEqual(['online', 'offline'])

    await waitFor(() => expect(h.handlers.has('remotes:updated')).toBe(true))
    act(() => h.handlers.get('remotes:updated')!([remote('gdrive', { status: 'error' })]))
    await waitFor(() => expect(screen.getAllByRole('img', { name: /Status:/ })).toHaveLength(1))
    expect(screen.getByRole('img', { name: 'Status: Error' })).toBeInTheDocument()
    expect(screen.queryByText('nas')).not.toBeInTheDocument()
  })

  it('opens in the current tab on click and a new tab on middle click', async () => {
    h.listRemotes.mockResolvedValue([remote('gdrive')])
    setup()
    const btn = await screen.findByRole('button', { name: /gdrive/ })
    fireEvent.click(btn)
    const t0 = useTabsStore.getState()
    expect(t0.tabs.find((t) => t.id === t0.activeTabId)!.location).toEqual({ remote: 'gdrive', path: '' })
    const count = t0.tabs.length
    fireEvent(btn, new MouseEvent('auxclick', { bubbles: true, cancelable: true, button: 1 }))
    expect(useTabsStore.getState().tabs.length).toBe(count + 1)
  })
})
