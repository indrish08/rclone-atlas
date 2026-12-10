import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { open } from '@tauri-apps/plugin-dialog'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'

import { api } from '@/lib/ipc'
import { useOperationError } from '@/hooks/operationError'
import { useSelectionStore } from '@/stores/selection'
import { useTabsStore } from '@/stores/tabs'
import type { ConflictInfo, DirectoryListing, FileEntry, RemotePath } from '@/types/ipc'

import { useClipboardStore } from './clipboard'
import { ExplorerView } from './ExplorerView'

const h = vi.hoisted(() => ({
  handlers: {} as Record<string, (payload: unknown) => void>,
  drop: null as null | ((e: { payload: unknown }) => void),
}))

vi.mock('@/lib/ipc', async (orig) => {
  const { mockIpcModule } = await import('@/test/mockIpc')
  const mod = mockIpcModule(await orig<typeof import('@/lib/ipc')>(), {})
  mod.onEvent = vi.fn(async (name: string, handler: (p: unknown) => void) => {
    h.handlers[name] = handler
    return () => {}
  }) as unknown as typeof mod.onEvent
  return mod
})
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn() }))
vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: async (cb: (e: { payload: unknown }) => void) => {
      h.drop = cb
      return () => {}
    },
  }),
}))

const here: RemotePath = { remote: 'gd', path: 'docs' }
const entry = (name: string, over: Partial<FileEntry> = {}): FileEntry => ({
  name,
  path: `docs/${name}`,
  isDir: false,
  size: 10,
  modTime: 1_700_000_000_000,
  mimeType: null,
  providerId: null,
  ...over,
})
const listing = (entries: FileEntry[], over: Partial<DirectoryListing> = {}): DirectoryListing => ({
  location: here,
  entries,
  state: 'fresh',
  lastRefreshedAt: 1_700_000_000_000,
  lastAttemptAt: 1_700_000_000_000,
  generation: 1,
  error: null,
  ...over,
})

const FILES = [
  entry('sub', { isDir: true, size: null }),
  entry('a.txt', { size: 300 }),
  entry('b.txt', { size: 100 }),
  entry('c.txt', { size: 200 }),
]

function renderExplorer() {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={qc}>
      <ExplorerView />
    </QueryClientProvider>,
  )
}
const rowNames = () =>
  screen.getAllByRole('option').map((r) => r.getAttribute('data-path')!.replace('docs/', ''))
const row = (name: string) => screen.getByRole('option', { name: new RegExp(name.replace('.', '\\.')) })

beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, 'clientHeight', { configurable: true, get: () => 600 })
  Object.defineProperty(HTMLElement.prototype, 'clientWidth', { configurable: true, get: () => 900 })
})

beforeEach(() => {
  localStorage.clear()
  h.drop = null
  useClipboardStore.getState().clear()
  useOperationError.getState().setError(null)
  useSelectionStore.getState().clear()
  useTabsStore.setState({
    tabs: [{ id: 't', location: here, history: [here], historyIndex: 0 }],
    activeTabId: 't',
  })
  vi.mocked(api.getDirectory).mockResolvedValue(listing(FILES))
  vi.mocked(api.getPreferences).mockResolvedValue({ showHidden: false } as never)
  vi.mocked(api.getRemoteCapabilities).mockResolvedValue({ usesTrash: true } as never)
  vi.mocked(api.checkConflicts).mockResolvedValue([])
  vi.mocked(api.enqueueTransfer).mockResolvedValue([])
  vi.mocked(api.deleteEntries).mockResolvedValue({ deleted: [], failed: [] })
  vi.mocked(api.openRemoteFile).mockResolvedValue({ status: 'started', jobId: 'j' })
  vi.mocked(open).mockReset()
})

describe('listing states', () => {
  it('renders the cached listing with folders first and "—" for unknown sizes', async () => {
    renderExplorer()
    await screen.findByText('a.txt')
    expect(rowNames()).toEqual(['sub', 'a.txt', 'b.txt', 'c.txt'])
    expect(within(row('sub')).getByText('—', { selector: 'div' })).toBeInTheDocument()
    expect(within(row('a.txt')).getByText('300 B')).toBeInTheDocument()
    expect(api.getDirectory).toHaveBeenCalledWith(here)
  })

  it('applies a directory:listing event and keeps the selection by path', async () => {
    renderExplorer()
    fireEvent.click(await screen.findByText('b.txt'))
    expect(useSelectionStore.getState().selected.map((e) => e.name)).toEqual(['b.txt'])

    await waitFor(() => expect(h.handlers['directory:listing']).toBeDefined())
    act(() =>
      h.handlers['directory:listing']!(
        listing([entry('0new.txt'), ...FILES.filter((f) => f.name !== 'c.txt')], { generation: 2 }),
      ),
    )
    await screen.findByText('0new.txt')
    expect(screen.queryByText('c.txt')).not.toBeInTheDocument()
    expect(row('b.txt')).toHaveAttribute('aria-selected', 'true')
    expect(useSelectionStore.getState().selected.map((e) => e.name)).toEqual(['b.txt'])
  })

  it('directory:status keeps entries', async () => {
    renderExplorer()
    await screen.findByText('a.txt')
    await waitFor(() => expect(h.handlers['directory:status']).toBeDefined())
    act(() =>
      h.handlers['directory:status']!({
        location: here,
        state: 'refreshFailed',
        lastRefreshedAt: 1,
        generation: 2,
        error: { kind: 'timeout', message: 'slow', retryable: true },
      }),
    )
    expect(screen.getByText('a.txt')).toBeInTheDocument()
  })

  it('shows Retry (never "empty") when loading fails without a snapshot', async () => {
    vi.mocked(api.getDirectory).mockRejectedValueOnce({
      kind: 'timeout',
      message: 'timed out',
      retryable: true,
    })
    renderExplorer()
    expect(await screen.findByRole('button', { name: 'Retry' })).toBeInTheDocument()
    expect(screen.getByText('timed out')).toBeInTheDocument()
    expect(screen.queryByText('This folder is empty')).not.toBeInTheDocument()

    vi.mocked(api.getDirectory).mockResolvedValueOnce(listing(FILES))
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))
    await screen.findByText('a.txt')
    expect(api.getDirectory).toHaveBeenLastCalledWith(here, true)
  })

  it('treats a failed listing with no snapshot as an error, not as empty', async () => {
    vi.mocked(api.getDirectory).mockResolvedValue(
      listing([], {
        state: 'refreshFailed',
        lastRefreshedAt: null,
        error: { kind: 'remoteUnavailable', message: 'offline', retryable: true },
      }),
    )
    renderExplorer()
    expect(await screen.findByRole('button', { name: 'Retry' })).toBeInTheDocument()
    expect(screen.queryByText('This folder is empty')).not.toBeInTheDocument()
  })

  it('shows a skeleton while a not-yet-indexed folder loads', async () => {
    vi.mocked(api.getDirectory).mockResolvedValue(listing([], { state: 'refreshing', lastRefreshedAt: null }))
    renderExplorer()
    expect(await screen.findByRole('status', { name: 'Loading folder' })).toBeInTheDocument()
    expect(screen.queryByText('This folder is empty')).not.toBeInTheDocument()
  })

  it('shows the empty message for an indexed, empty folder', async () => {
    vi.mocked(api.getDirectory).mockResolvedValue(listing([]))
    renderExplorer()
    expect(await screen.findByText('This folder is empty')).toBeInTheDocument()
  })

  it('shows a prompt when no remote is chosen', () => {
    useTabsStore.setState({ tabs: [{ id: 't', location: null, history: [], historyIndex: -1 }] })
    renderExplorer()
    expect(screen.getByText('No remote chosen')).toBeInTheDocument()
  })
})

describe('selection, sorting, filtering, keyboard', () => {
  it('supports click, ctrl-click, shift-range, ctrl+A and Escape', async () => {
    renderExplorer()
    fireEvent.click(await screen.findByText('a.txt'))
    expect(row('a.txt')).toHaveAttribute('aria-selected', 'true')
    fireEvent.click(row('c.txt'), { ctrlKey: true })
    expect(row('a.txt')).toHaveAttribute('aria-selected', 'true')
    expect(row('c.txt')).toHaveAttribute('aria-selected', 'true')
    expect(row('b.txt')).toHaveAttribute('aria-selected', 'false')

    fireEvent.click(row('sub'))
    fireEvent.click(row('b.txt'), { shiftKey: true })
    expect(
      useSelectionStore
        .getState()
        .selected.map((e) => e.name)
        .sort(),
    ).toEqual(['a.txt', 'b.txt', 'sub'])

    fireEvent.keyDown(document.body, { key: 'a', ctrlKey: true })
    expect(useSelectionStore.getState().selected).toHaveLength(4)
    fireEvent.keyDown(document.body, { key: 'Escape' })
    expect(useSelectionStore.getState().selected).toHaveLength(0)
  })

  it('navigates with arrow keys and opens a folder with Enter', async () => {
    renderExplorer()
    await screen.findByText('a.txt')
    const list = screen.getByRole('listbox')
    fireEvent.keyDown(list, { key: 'ArrowDown' })
    expect(row('sub')).toHaveAttribute('aria-selected', 'true')
    fireEvent.keyDown(list, { key: 'ArrowDown' })
    fireEvent.keyDown(list, { key: 'End' })
    expect(row('c.txt')).toHaveAttribute('aria-selected', 'true')
    fireEvent.keyDown(list, { key: 'Home' })
    fireEvent.keyDown(list, { key: 'Enter' })
    expect(useTabsStore.getState().tabs[0]!.location).toEqual({ remote: 'gd', path: 'docs/sub' })
  })

  it('sorts by clicking headers and persists the choice', async () => {
    renderExplorer()
    await screen.findByText('a.txt')
    fireEvent.click(screen.getByRole('button', { name: /^Size/ }))
    expect(rowNames()).toEqual(['sub', 'b.txt', 'c.txt', 'a.txt'])
    fireEvent.click(screen.getByRole('button', { name: /^Size/ }))
    expect(rowNames()).toEqual(['sub', 'a.txt', 'c.txt', 'b.txt'])
    expect(JSON.parse(localStorage.getItem('atlas.explorer.sort')!)).toEqual({ key: 'size', dir: 'desc' })
  })

  it('filters the current directory locally', async () => {
    renderExplorer()
    await screen.findByText('a.txt')
    const callsBefore = vi.mocked(api.getDirectory).mock.calls.length
    fireEvent.change(screen.getByLabelText('Filter this folder'), { target: { value: 'B.T' } })
    expect(rowNames()).toEqual(['b.txt'])
    fireEvent.change(screen.getByLabelText('Filter this folder'), { target: { value: 'zzz' } })
    expect(screen.getByText('No items match the filter')).toBeInTheDocument()
    expect(api.getDirectory).toHaveBeenCalledTimes(callsBefore)
  })

  it('confirms dangerous files before opening them', async () => {
    vi.mocked(api.openRemoteFile).mockResolvedValueOnce({
      status: 'needsConfirmation',
      reason: 'Executable file',
    })
    renderExplorer()
    fireEvent.doubleClick(await screen.findByText('a.txt'))
    expect(await screen.findByText('Executable file')).toBeInTheDocument()
    expect(api.openRemoteFile).toHaveBeenCalledWith({ remote: 'gd', path: 'docs/a.txt' }, false)
    fireEvent.click(screen.getByRole('button', { name: 'Open Anyway' }))
    expect(api.openRemoteFile).toHaveBeenLastCalledWith({ remote: 'gd', path: 'docs/a.txt' }, true)
  })
})

describe('delete', () => {
  it('requires confirmation and states the trash behaviour', async () => {
    renderExplorer()
    fireEvent.click(await screen.findByText('b.txt'))
    fireEvent.keyDown(document.body, { key: 'Delete' })

    expect(await screen.findByText('Delete “b.txt”?')).toBeInTheDocument()
    expect(await screen.findByText("Items will be moved to the provider's trash.")).toBeInTheDocument()
    expect(api.deleteEntries).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(screen.queryByText('Delete “b.txt”?')).not.toBeInTheDocument())
    expect(api.deleteEntries).not.toHaveBeenCalled()

    fireEvent.keyDown(document.body, { key: 'Delete' })
    fireEvent.click(await screen.findByRole('button', { name: 'Delete' }))
    await waitFor(() =>
      expect(api.deleteEntries).toHaveBeenCalledWith([{ remote: 'gd', path: 'docs/b.txt' }], true),
    )
  })

  it('warns about permanent deletion when the remote has no trash', async () => {
    vi.mocked(api.getRemoteCapabilities).mockResolvedValue({ usesTrash: false } as never)
    renderExplorer()
    fireEvent.click(await screen.findByText('b.txt'))
    fireEvent.click(row('c.txt'), { ctrlKey: true })
    fireEvent.keyDown(document.body, { key: 'Delete' })
    expect(await screen.findByText('Delete 2 items?')).toBeInTheDocument()
    expect(await screen.findByText(/permanently deleted/)).toBeInTheDocument()
  })

  it('reports partial failures instead of closing silently', async () => {
    vi.mocked(api.deleteEntries).mockResolvedValue({
      deleted: [],
      failed: [
        {
          location: { remote: 'gd', path: 'docs/b.txt' },
          error: { kind: 'permissionDenied', message: 'denied', retryable: false },
        },
      ],
    })
    renderExplorer()
    fireEvent.click(await screen.findByText('b.txt'))
    fireEvent.keyDown(document.body, { key: 'Delete' })
    fireEvent.click(await screen.findByRole('button', { name: 'Delete' }))
    expect(await screen.findByText(/denied/)).toBeInTheDocument()
  })
})

describe('transfers and conflicts', () => {
  const conflict: ConflictInfo = {
    source: { type: 'local', path: '/tmp/a.txt' },
    destination: { type: 'remote', location: { remote: 'gd', path: 'docs/a.txt' } },
    destinationIsDir: false,
    destinationSize: 1,
    destinationModTime: null,
  }

  it('enqueues straight away when nothing conflicts (never overwriting by default)', async () => {
    vi.mocked(open).mockResolvedValue(['/tmp/new.txt'])
    renderExplorer()
    await screen.findByText('a.txt')
    fireEvent.click(screen.getByRole('button', { name: /Upload Files/ }))
    await waitFor(() => expect(api.enqueueTransfer).toHaveBeenCalled())
    expect(api.enqueueTransfer).toHaveBeenCalledWith({
      kind: 'upload',
      sources: [{ type: 'local', path: '/tmp/new.txt' }],
      destination: { type: 'remote', location: here },
      conflict: 'error',
    })
    expect(open).toHaveBeenCalledWith(expect.objectContaining({ multiple: true, directory: false }))
  })

  it('asks how to resolve conflicts and applies the choice to the whole batch', async () => {
    vi.mocked(open).mockResolvedValue(['/tmp/a.txt'])
    vi.mocked(api.checkConflicts).mockResolvedValue([conflict])
    renderExplorer()
    await screen.findByText('a.txt')
    fireEvent.click(screen.getByRole('button', { name: /Upload Files/ }))

    expect(await screen.findByText('An item with this name already exists')).toBeInTheDocument()
    expect(api.enqueueTransfer).not.toHaveBeenCalled()
    for (const name of ['Skip', 'Replace', 'Keep Both', 'Cancel']) {
      expect(screen.getByRole('button', { name })).toBeInTheDocument()
    }
    fireEvent.click(screen.getByRole('button', { name: 'Keep Both' }))
    await waitFor(() => expect(api.enqueueTransfer).toHaveBeenCalledTimes(1))
    expect(vi.mocked(api.enqueueTransfer).mock.calls[0]![0]).toMatchObject({
      kind: 'upload',
      conflict: 'keepBoth',
    })
  })

  it('Cancel on the conflict dialog enqueues nothing', async () => {
    vi.mocked(open).mockResolvedValue(['/tmp/a.txt'])
    vi.mocked(api.checkConflicts).mockResolvedValue([conflict])
    renderExplorer()
    await screen.findByText('a.txt')
    fireEvent.click(screen.getByRole('button', { name: /Upload Files/ }))
    fireEvent.click(await screen.findByRole('button', { name: 'Cancel' }))
    await waitFor(() =>
      expect(screen.queryByText('An item with this name already exists')).not.toBeInTheDocument(),
    )
    expect(api.enqueueTransfer).not.toHaveBeenCalled()
  })

  it('uploads files dropped from the OS and highlights the drop target', async () => {
    renderExplorer()
    await screen.findByText('a.txt')
    await waitFor(() => expect(h.drop).not.toBeNull())
    act(() => h.drop!({ payload: { type: 'enter', paths: ['/x/f.bin'], position: { x: 1, y: 1 } } }))
    expect(screen.getByText(/Drop to upload/)).toBeInTheDocument()
    act(() => h.drop!({ payload: { type: 'drop', paths: ['/x/f.bin'], position: { x: 1, y: 1 } } }))
    expect(screen.queryByText(/Drop to upload/)).not.toBeInTheDocument()
    await waitFor(() => expect(api.enqueueTransfer).toHaveBeenCalled())
    expect(vi.mocked(api.enqueueTransfer).mock.calls[0]![0].sources).toEqual([
      { type: 'local', path: '/x/f.bin' },
    ])
  })

  it('downloads the selection to a chosen folder', async () => {
    vi.mocked(open).mockResolvedValue('/home/me/dl')
    renderExplorer()
    fireEvent.contextMenu(await screen.findByText('b.txt'))
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Download…' }))
    await waitFor(() => expect(api.enqueueTransfer).toHaveBeenCalled())
    expect(vi.mocked(api.enqueueTransfer).mock.calls[0]![0]).toEqual({
      kind: 'download',
      sources: [{ type: 'remote', location: { remote: 'gd', path: 'docs/b.txt' } }],
      destination: { type: 'local', path: '/home/me/dl' },
      conflict: 'error',
    })
  })

  it('cut + paste moves between folders via enqueueTransfer', async () => {
    renderExplorer()
    fireEvent.contextMenu(await screen.findByText('b.txt'))
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Cut (Move)' }))
    // Pretend the user navigated elsewhere.
    act(() => useClipboardStore.setState({ items: [{ remote: 'other', path: 'x/b.txt' }] }))
    fireEvent.contextMenu(screen.getByRole('listbox'))
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Paste into here' }))
    await waitFor(() => expect(api.enqueueTransfer).toHaveBeenCalled())
    expect(vi.mocked(api.enqueueTransfer).mock.calls[0]![0]).toEqual({
      kind: 'move',
      sources: [{ type: 'remote', location: { remote: 'other', path: 'x/b.txt' } }],
      destination: { type: 'remote', location: here },
      conflict: 'error',
    })
    await waitFor(() => expect(useClipboardStore.getState().items).toHaveLength(0))
  })
})

describe('revalidation, races and errors', () => {
  it('asks the backend again when a cached folder is revisited, keeping the old rows meanwhile', async () => {
    renderExplorer()
    await screen.findByText('a.txt')
    act(() => useTabsStore.getState().openLocation({ remote: 'gd', path: 'docs/sub' }))
    await waitFor(() => expect(api.getDirectory).toHaveBeenCalledWith({ remote: 'gd', path: 'docs/sub' }))
    const before = vi.mocked(api.getDirectory).mock.calls.filter((c) => c[0].path === 'docs').length
    let release!: (l: DirectoryListing) => void
    vi.mocked(api.getDirectory).mockImplementationOnce(() => new Promise((r) => (release = r)))
    act(() => useTabsStore.getState().back())
    // cached data is shown immediately even though the revalidating call is pending
    expect(await screen.findByText('a.txt')).toBeInTheDocument()
    await waitFor(() =>
      expect(vi.mocked(api.getDirectory).mock.calls.filter((c) => c[0].path === 'docs').length).toBe(
        before + 1,
      ),
    )
    release(listing(FILES))
  })

  it('does not let a slow getDirectory overwrite a newer listing event', async () => {
    let release!: (l: DirectoryListing) => void
    vi.mocked(api.getDirectory).mockImplementationOnce(() => new Promise((r) => (release = r)))
    renderExplorer()
    await waitFor(() => expect(h.handlers['directory:listing']).toBeDefined())
    await waitFor(() => expect(release).toBeDefined())
    act(() => h.handlers['directory:listing']!(listing([entry('fresh.txt')], { generation: 5 })))
    await screen.findByText('fresh.txt')
    await act(async () => release(listing(FILES, { generation: 1 })))
    expect(screen.getByText('fresh.txt')).toBeInTheDocument()
    expect(screen.queryByText('b.txt')).not.toBeInTheDocument()
  })

  it('surfaces a failed refresh in the error banner', async () => {
    vi.mocked(api.refreshDirectory).mockRejectedValue({
      kind: 'timeout',
      message: 'too slow',
      retryable: true,
    })
    renderExplorer()
    await screen.findByText('a.txt')
    fireEvent.keyDown(document.body, { key: 'F5' })
    expect(await screen.findByRole('alert')).toHaveTextContent('Refresh failed: too slow')
    expect(screen.getByText('a.txt')).toBeInTheDocument()
  })
})

describe('virtualisation', () => {
  it('renders only a window of rows for 50k entries', async () => {
    const many = Array.from({ length: 50_000 }, (_, i) => entry(`f${String(i).padStart(5, '0')}.txt`))
    vi.mocked(api.getDirectory).mockResolvedValue(listing(many))
    renderExplorer()
    await screen.findByText('f00000.txt')
    const rows = screen.getAllByRole('option').length
    expect(rows).toBeGreaterThan(10)
    expect(rows).toBeLessThan(100)
  })
})

describe('shortcut typing guard', () => {
  it('does not trigger Delete / Backspace shortcuts while typing in the filter box', async () => {
    useTabsStore.setState({
      tabs: [{ id: 't', location: here, history: [here], historyIndex: 0 }],
    })
    renderExplorer()
    fireEvent.click(await screen.findByText('b.txt'))
    const input = screen.getByLabelText('Filter this folder')
    input.focus()
    fireEvent.keyDown(input, { key: 'Delete' })
    fireEvent.keyDown(input, { key: 'Backspace' })
    fireEvent.keyDown(input, { key: 't', ctrlKey: true })
    expect(screen.queryByText('Delete “b.txt”?')).not.toBeInTheDocument()
    expect(useTabsStore.getState().tabs).toHaveLength(1)
    expect(useTabsStore.getState().tabs[0]!.location).toEqual(here)
  })
})

describe('delete wording for unknown trash support', () => {
  it('says items may be permanently deleted when usesTrash is null', async () => {
    vi.mocked(api.getRemoteCapabilities).mockResolvedValue({ usesTrash: null } as never)
    renderExplorer()
    fireEvent.click(await screen.findByText('b.txt'))
    fireEvent.keyDown(document.body, { key: 'Delete' })
    expect(await screen.findByText(/Items may be permanently deleted/)).toBeInTheDocument()
  })
})

describe('reveal in folder (search integration)', () => {
  it('keeps an entry selected when openLocation is followed by setSelected', async () => {
    useTabsStore.setState({
      tabs: [{ id: 't', location: { remote: 'gd', path: '' }, history: [], historyIndex: 0 }],
    })
    vi.mocked(api.getDirectory).mockImplementation(async (l) => ({ ...listing(FILES), location: l }))
    renderExplorer()
    await waitFor(() => expect(api.getDirectory).toHaveBeenCalled())
    act(() => {
      useTabsStore.getState().openLocation(here)
      useSelectionStore.getState().setSelected([entry('c.txt')])
    })
    await screen.findByText('c.txt')
    await waitFor(() => expect(row('c.txt')).toHaveAttribute('aria-selected', 'true'))
    expect(useSelectionStore.getState().selected.map((e) => e.name)).toEqual(['c.txt'])
  })

  it('adopts a reveal selection when already in that folder', async () => {
    renderExplorer()
    await screen.findByText('a.txt')
    act(() => useSelectionStore.getState().setSelected([entry('b.txt')]))
    await waitFor(() => expect(row('b.txt')).toHaveAttribute('aria-selected', 'true'))
  })
})
