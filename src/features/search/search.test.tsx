import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

import { SearchBox } from '@/features/search/SearchBox'
import { SearchPanel } from '@/features/search/SearchPanel'
import { buildCacheQuery, parseExtensions, resolveScope } from '@/features/search/searchQuery'
import { DEFAULT_FILTERS, useSearchStore } from '@/features/search/searchStore'
import { useSelectionStore } from '@/stores/selection'
import { useTabsStore } from '@/stores/tabs'
import { useUiStore } from '@/stores/ui'
import type { LiveSearchEvent, SearchResult } from '@/types/ipc'

const h = vi.hoisted(() => ({
  searchCache: vi.fn(),
  startLive: vi.fn(),
  cancelLive: vi.fn(),
  openFile: vi.fn(),
  handlers: new Map<string, (p: unknown) => void>(),
}))

vi.mock('@/lib/ipc', async (orig) => {
  const { mockIpcModule } = await import('@/test/mockIpc')
  const m = mockIpcModule(await orig(), {
    searchCache: h.searchCache,
    startLiveSearch: h.startLive,
    cancelLiveSearch: h.cancelLive,
    openRemoteFile: h.openFile,
  })
  return {
    ...m,
    onEvent: vi.fn(async (name: string, fn: (p: unknown) => void) => {
      h.handlers.set(name, fn)
      return () => h.handlers.delete(name)
    }),
  }
})

const result = (name: string, dir = 'docs'): SearchResult => ({
  remote: 'gdrive',
  entry: {
    name,
    path: `${dir}/${name}`,
    isDir: false,
    size: 2048,
    modTime: 1_700_000_000_000,
    mimeType: null,
    providerId: null,
  },
  indexedAt: Date.now() - 5 * 60_000,
})

function setup() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <SearchBox />
      <SearchPanel />
    </QueryClientProvider>,
  )
}

const emit = (e: LiveSearchEvent) => act(() => h.handlers.get('search:live')!(e))

beforeAll(() => {
  // jsdom has no layout; give the virtual list a viewport.
  Object.defineProperty(HTMLElement.prototype, 'clientHeight', { configurable: true, value: 600 })
  Object.defineProperty(HTMLElement.prototype, 'clientWidth', { configurable: true, value: 800 })
})

beforeEach(() => {
  vi.clearAllMocks()
  h.handlers.clear()
  h.searchCache.mockResolvedValue([])
  useSearchStore.setState({ ...DEFAULT_FILTERS, text: '', scope: 'directory' })
  useUiStore.setState({ searchOpen: false })
  useSelectionStore.setState({ selected: [] })
  useTabsStore.getState().openLocation({ remote: 'gdrive', path: 'docs' })
})

describe('search', () => {
  it('debounces typing, searches the cache only and never starts a live search', async () => {
    h.searchCache.mockResolvedValue([result('report.pdf')])
    setup()
    const box = screen.getByRole('searchbox')
    fireEvent.change(box, { target: { value: 'r' } })
    fireEvent.change(box, { target: { value: 're' } })
    fireEvent.change(box, { target: { value: 'rep' } })
    expect(h.searchCache).not.toHaveBeenCalled()

    await waitFor(() => expect(h.searchCache).toHaveBeenCalledTimes(1))
    expect(h.searchCache.mock.calls[0]![0]).toMatchObject({
      text: 'rep',
      scope: { type: 'directory', location: { remote: 'gdrive', path: 'docs' } },
    })
    expect(await screen.findByText('report.pdf')).toBeInTheDocument()
    expect(screen.getByText(/indexed 5 minutes ago/)).toBeInTheDocument()
    expect(screen.getByText('Searches previously opened folders only')).toBeInTheDocument()
    expect(h.startLive).not.toHaveBeenCalled()
  })

  it('live search needs confirmation, streams marked results and can be cancelled', async () => {
    useUiStore.setState({ searchOpen: true })
    useSearchStore.setState({ text: 'invoice' })
    h.startLive.mockResolvedValue('s1')
    setup()
    await waitFor(() => expect(h.searchCache).toHaveBeenCalled())

    fireEvent.click(screen.getByRole('button', { name: 'Search remote…' }))
    expect(h.startLive).not.toHaveBeenCalled()
    expect(await screen.findByText(/API quota/)).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Search remote' }))
    await waitFor(() =>
      expect(h.startLive).toHaveBeenCalledWith(
        { type: 'directory', location: { remote: 'gdrive', path: 'docs' } },
        'invoice',
      ),
    )

    await emit({ type: 'progress', searchId: 's1', directoriesScanned: 7 })
    await emit({ type: 'results', searchId: 's1', results: [result('invoice-2024.pdf')] })
    expect(await screen.findByText('invoice-2024.pdf')).toBeInTheDocument()
    expect(screen.getByText('live')).toBeInTheDocument()
    expect(screen.getByText(/7 folders scanned/)).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(h.cancelLive).toHaveBeenCalledWith('s1'))
    await emit({ type: 'finished', searchId: 's1', cancelled: true, error: null })
    expect(await screen.findByText(/Remote search cancelled/)).toBeInTheDocument()
  })

  it('drops live results when the text changes and when the panel closes', async () => {
    useUiStore.setState({ searchOpen: true })
    useSearchStore.setState({ text: 'invoice' })
    h.startLive.mockResolvedValue('s1')
    setup()
    fireEvent.click(await screen.findByRole('button', { name: 'Search remote…' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Search remote' }))
    await waitFor(() => expect(h.startLive).toHaveBeenCalled())
    await waitFor(() => expect(h.handlers.has('search:live')).toBe(true))
    await emit({ type: 'results', searchId: 's1', results: [result('invoice-2024.pdf')] })
    expect(await screen.findByText('invoice-2024.pdf')).toBeInTheDocument()

    // text changes: the stale run is cancelled and its results disappear
    act(() => useSearchStore.setState({ text: 'other' }))
    await waitFor(() => expect(screen.queryByText('invoice-2024.pdf')).not.toBeInTheDocument())
    await waitFor(() => expect(h.cancelLive).toHaveBeenCalledWith('s1'))

    // back to the old text: still gone (not resurrected)
    act(() => useSearchStore.setState({ text: 'invoice' }))
    await emit({ type: 'results', searchId: 's1', results: [result('late.pdf')] })
    expect(screen.queryByText('late.pdf')).not.toBeInTheDocument()
    expect(screen.queryByText('invoice-2024.pdf')).not.toBeInTheDocument()
  })

  it('does not bring live results back after close and reopen', async () => {
    useUiStore.setState({ searchOpen: true })
    useSearchStore.setState({ text: 'invoice' })
    h.startLive.mockResolvedValue('s2')
    setup()
    fireEvent.click(await screen.findByRole('button', { name: 'Search remote…' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Search remote' }))
    await waitFor(() => expect(h.startLive).toHaveBeenCalled())
    await waitFor(() => expect(h.handlers.has('search:live')).toBe(true))
    await emit({ type: 'results', searchId: 's2', results: [result('keep.pdf')] })
    expect(await screen.findByText('keep.pdf')).toBeInTheDocument()
    act(() => useUiStore.setState({ searchOpen: false }))
    await waitFor(() => expect(h.cancelLive).toHaveBeenCalledWith('s2'))
    act(() => useUiStore.setState({ searchOpen: true }))
    await waitFor(() => expect(screen.queryByText('keep.pdf')).not.toBeInTheDocument())
  })

  it('shows the containing folder and selects the result', async () => {
    useUiStore.setState({ searchOpen: true })
    useSearchStore.setState({ text: 'rep' })
    const r = result('report.pdf', 'a/b')
    h.searchCache.mockResolvedValue([r])
    setup()
    fireEvent.click(await screen.findByRole('button', { name: 'Show report.pdf in its folder' }))
    const tabs = useTabsStore.getState()
    expect(tabs.tabs.find((t) => t.id === tabs.activeTabId)!.location).toEqual({
      remote: 'gdrive',
      path: 'a/b',
    })
    expect(useSelectionStore.getState().selected).toEqual([r.entry])
  })
})

describe('searchQuery', () => {
  it('normalises extensions and filters', () => {
    expect(parseExtensions('.JPG, *.png  jpg')).toEqual(['jpg', 'png'])
    const q = buildCacheQuery(
      ' x ',
      { type: 'all' },
      {
        ...DEFAULT_FILTERS,
        kind: 'files',
        minSizeMb: '1',
        maxSizeMb: 'abc',
        modifiedAfter: '2024-01-02',
      },
    )
    expect(q).toMatchObject({ text: 'x', kind: 'files', minSize: 1048576, maxSize: null, limit: 500 })
    expect(q.modifiedAfter).toBe(new Date(2024, 0, 2).getTime())
  })

  it('falls back to all remotes without a location', () => {
    expect(resolveScope('directory', null)).toEqual({ type: 'all' })
    expect(resolveScope('remote', { remote: 'a', path: 'x' })).toEqual({ type: 'remote', remote: 'a' })
  })
})
