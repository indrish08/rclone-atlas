import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { useShortcuts } from '@/hooks/useShortcuts'
import { api } from '@/lib/ipc'
import { useSelectionStore } from '@/stores/selection'
import { useTabsStore } from '@/stores/tabs'
import type { DirectoryListing, FileEntry, RemotePath } from '@/types/ipc'

import { useAddressBarStore } from './addressBarStore'
import { Breadcrumbs } from './Breadcrumbs'
import { DirectoryStatusBar } from './DirectoryStatusBar'
import { NavigationControls } from './NavigationControls'
import { TabBar } from './TabBar'
import { cacheStatusText, relativeTime } from './time'

vi.mock('@/lib/ipc', async (orig) => {
  const { mockIpcModule } = await import('@/test/mockIpc')
  return mockIpcModule(await orig<typeof import('@/lib/ipc')>(), {})
})

const loc = (path: string): RemotePath => ({ remote: 'gd', path })
const listing = (over: Partial<DirectoryListing> = {}): DirectoryListing => ({
  location: loc('a/b'),
  entries: [],
  state: 'fresh',
  lastRefreshedAt: Date.now() - 3 * 60_000,
  lastAttemptAt: null,
  generation: 1,
  error: null,
  ...over,
})
const file = (name: string, size: number | null): FileEntry => ({
  name,
  path: name,
  isDir: false,
  size,
  modTime: null,
  mimeType: null,
  providerId: null,
})

function setTabs(location: RemotePath | null, extra: RemotePath[] = []) {
  const tabs = [
    { id: 't0', location, history: location ? [location] : [], historyIndex: location ? 0 : -1 },
  ].concat(extra.map((l, i) => ({ id: `t${i + 1}`, location: l, history: [l], historyIndex: 0 })))
  useTabsStore.setState({ tabs, activeTabId: 't0' })
}
function wrap(ui: React.ReactNode) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(<QueryClientProvider client={qc}>{ui}</QueryClientProvider>)
}

beforeEach(() => {
  useAddressBarStore.setState({ editing: false })
  useSelectionStore.getState().clear()
  vi.mocked(api.getDirectory).mockResolvedValue(listing())
  vi.mocked(api.listRemotes).mockResolvedValue([{ name: 'gd' } as never])
  vi.mocked(api.getPreferences).mockResolvedValue({ restoreTabs: false } as never)
  vi.mocked(api.saveSession).mockResolvedValue()
})

describe('time helpers', () => {
  it('formats relative time and cache status', () => {
    const now = 1_000_000_000
    expect(relativeTime(now - 10_000, now)).toBe('just now')
    expect(relativeTime(now - 3 * 60_000, now)).toBe('3 min ago')
    expect(relativeTime(now - 2 * 3_600_000, now)).toBe('2 h ago')
    const base = listing({ lastRefreshedAt: now - 3 * 60_000 })
    expect(cacheStatusText(base, now)).toBe('Updated 3 min ago')
    expect(cacheStatusText({ ...base, state: 'offlineCached' }, now)).toBe('Offline — cached')
    expect(cacheStatusText({ ...base, state: 'refreshFailed' }, now)).toBe('Refresh failed — showing cached')
  })
})

describe('NavigationControls', () => {
  it('enables buttons according to history and navigates', async () => {
    setTabs(loc('a'))
    useTabsStore.getState().openLocation(loc('a/b'))
    wrap(<NavigationControls />)
    expect(screen.getByRole('button', { name: 'Forward' })).toBeDisabled()
    fireEvent.click(screen.getByRole('button', { name: 'Back' }))
    expect(useTabsStore.getState().tabs[0]!.location).toEqual(loc('a'))
    expect(screen.getByRole('button', { name: 'Back' })).toBeDisabled()
    fireEvent.click(screen.getByRole('button', { name: 'Forward' }))
    fireEvent.click(screen.getByRole('button', { name: 'Up' }))
    expect(useTabsStore.getState().tabs[0]!.location).toEqual(loc('a'))
  })

  it('refresh asks the backend to revalidate the active directory', async () => {
    setTabs(loc('a'))
    vi.mocked(api.refreshDirectory).mockResolvedValue()
    wrap(<NavigationControls />)
    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }))
    await waitFor(() => expect(api.refreshDirectory).toHaveBeenCalledWith(loc('a')))
  })
})

describe('Breadcrumbs', () => {
  it('navigates when a segment is clicked', () => {
    setTabs(loc('a/b/c'))
    wrap(<Breadcrumbs />)
    fireEvent.click(screen.getByRole('button', { name: 'b' }))
    expect(useTabsStore.getState().tabs[0]!.location).toEqual(loc('a/b'))
  })

  it('Ctrl+L edits the location; Enter validates and navigates', async () => {
    setTabs(loc('a'))
    function Host() {
      useShortcuts()
      return <Breadcrumbs />
    }
    wrap(<Host />)
    fireEvent.keyDown(document.body, { key: 'l', ctrlKey: true })
    const input = await screen.findByLabelText('Location')
    expect(input).toHaveValue('gd:a')

    fireEvent.change(input, { target: { value: 'nope:x' } })
    await waitFor(() => expect(api.listRemotes).toHaveBeenCalled())
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(await screen.findByRole('alert')).toHaveTextContent('Unknown remote')
    expect(useTabsStore.getState().tabs[0]!.location).toEqual(loc('a'))

    fireEvent.change(input, { target: { value: 'gd:/x//y/' } })
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(useTabsStore.getState().tabs[0]!.location).toEqual(loc('x/y'))
    await waitFor(() => expect(screen.queryByLabelText('Location')).not.toBeInTheDocument())
  })
})

describe('TabBar', () => {
  it('creates, switches, duplicates and closes tabs', () => {
    setTabs(loc('a'), [loc('z')])
    wrap(<TabBar />)
    expect(screen.getAllByRole('tab')).toHaveLength(2)
    fireEvent.click(screen.getByRole('button', { name: 'New tab' }))
    expect(screen.getAllByRole('tab')).toHaveLength(3)
    expect(screen.getByText('New Tab')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('tab', { name: /^z/ }))
    expect(useTabsStore.getState().activeTabId).toBe('t1')
    fireEvent.click(screen.getByRole('button', { name: 'Close tab z' }))
    expect(screen.getAllByRole('tab')).toHaveLength(2)
  })

  it('saves the session (debounced) after tabs change', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    try {
      setTabs(loc('a'))
      wrap(<TabBar />)
      await act(async () => {
        await vi.advanceTimersByTimeAsync(10)
      })
      act(() => useTabsStore.getState().openLocation(loc('a/b')))
      expect(api.saveSession).not.toHaveBeenCalled()
      await act(async () => {
        await vi.advanceTimersByTimeAsync(600)
      })
      expect(api.saveSession).toHaveBeenCalledTimes(1)
      expect(vi.mocked(api.saveSession).mock.calls[0]![0]).toEqual({
        tabs: [{ id: 't0', location: loc('a/b') }],
        activeTabId: 't0',
      })
    } finally {
      vi.useRealTimers()
    }
  })

  it('restores tabs from the saved session when restoreTabs is on', async () => {
    useTabsStore.setState({
      tabs: [{ id: 'x', location: null, history: [], historyIndex: -1 }],
      activeTabId: 'x',
    })
    vi.mocked(api.getPreferences).mockResolvedValue({ restoreTabs: true } as never)
    vi.mocked(api.getSession).mockResolvedValue({
      tabs: [
        { id: 'r1', location: loc('one') },
        { id: 'r2', location: loc('two') },
      ],
      activeTabId: 'r2',
    })
    wrap(<TabBar />)
    await waitFor(() => expect(useTabsStore.getState().activeTabId).toBe('r2'))
    expect(useTabsStore.getState().tabs.map((t) => t.id)).toEqual(['r1', 'r2'])
  })
})

describe('DirectoryStatusBar', () => {
  it('shows item count, selection summary and cache state', async () => {
    setTabs(loc('a/b'))
    vi.mocked(api.getDirectory).mockResolvedValue(
      listing({ entries: [file('a', 1024), file('b', 1024), file('c', 5)] }),
    )
    wrap(<DirectoryStatusBar />)
    expect(await screen.findByText('3 items')).toBeInTheDocument()
    expect(screen.getByText('Updated 3 min ago')).toBeInTheDocument()
    act(() => useSelectionStore.getState().setSelected([file('a', 1024), file('b', 1024)]))
    expect(screen.getByText('2 selected · 2.0 KB')).toBeInTheDocument()
  })

  it('shows the offline/failed wording', async () => {
    setTabs(loc('a/b'))
    vi.mocked(api.getDirectory).mockResolvedValue(listing({ state: 'refreshFailed' }))
    wrap(<DirectoryStatusBar />)
    expect(await screen.findByText('Refresh failed — showing cached')).toBeInTheDocument()
  })
})

describe('history shortcuts', () => {
  function Host() {
    useShortcuts()
    return <input aria-label="field" />
  }
  it('Alt+Left/Right/Up navigate, but not while typing in an input', () => {
    setTabs(loc('a'))
    useTabsStore.getState().openLocation(loc('a/b'))
    useTabsStore.getState().openLocation(loc('a/b/c'))
    wrap(<Host />)
    fireEvent.keyDown(document.body, { key: 'ArrowLeft', altKey: true })
    expect(useTabsStore.getState().tabs[0]!.location).toEqual(loc('a/b'))
    fireEvent.keyDown(document.body, { key: 'ArrowRight', altKey: true })
    expect(useTabsStore.getState().tabs[0]!.location).toEqual(loc('a/b/c'))
    fireEvent.keyDown(document.body, { key: 'ArrowUp', altKey: true })
    expect(useTabsStore.getState().tabs[0]!.location).toEqual(loc('a/b'))

    const field = screen.getByLabelText('field')
    fireEvent.keyDown(field, { key: 'ArrowLeft', altKey: true })
    fireEvent.keyDown(field, { key: 'Backspace' })
    fireEvent.keyDown(field, { key: 't', ctrlKey: true })
    expect(useTabsStore.getState().tabs[0]!.location).toEqual(loc('a/b'))
    expect(useTabsStore.getState().tabs).toHaveLength(1)
    // Backspace outside inputs goes up.
    fireEvent.keyDown(document.body, { key: 'Backspace' })
    expect(useTabsStore.getState().tabs[0]!.location).toEqual(loc('a'))
  })
})
