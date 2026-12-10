import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { TooltipProvider } from '@/components/ui/tooltip'
import { BookmarksSection } from '@/features/bookmarks/BookmarksSection'
import { moveItem } from '@/features/bookmarks/useBookmarks'
import { useTabsStore } from '@/stores/tabs'
import type { Bookmark, Remote } from '@/types/ipc'

const h = vi.hoisted(() => ({
  listBookmarks: vi.fn(),
  listRemotes: vi.fn(),
  reorderBookmarks: vi.fn(),
  renameBookmark: vi.fn(),
  removeBookmark: vi.fn(),
}))

vi.mock('@/lib/ipc', async (orig) => {
  const { mockIpcModule } = await import('@/test/mockIpc')
  return mockIpcModule(await orig(), h)
})

const bm = (id: number, name: string, remote = 'gdrive', path = ''): Bookmark => ({
  id,
  name,
  location: { remote, path },
  position: id,
  createdAt: 1,
})
const remote = (name: string): Remote => ({
  name,
  backendType: 'drive',
  status: 'online',
  lastSuccessAt: null,
  lastError: null,
  hasCache: false,
  capabilities: null,
})

function setup() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <TooltipProvider>
        <BookmarksSection />
      </TooltipProvider>
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  vi.clearAllMocks()
  h.listBookmarks.mockResolvedValue([
    bm(1, 'Docs', 'gdrive', 'docs'),
    bm(2, 'Photos', 'gdrive', 'photos'),
    bm(3, 'Old', 'gone'),
  ])
  h.listRemotes.mockResolvedValue([remote('gdrive')])
  h.reorderBookmarks.mockResolvedValue(undefined)
  h.renameBookmark.mockResolvedValue(undefined)
  h.removeBookmark.mockResolvedValue(undefined)
})

describe('moveItem', () => {
  it('moves and clamps', () => {
    expect(moveItem([1, 2, 3], 0, 1)).toEqual([2, 1, 3])
    expect(moveItem([1, 2, 3], 2, -5)).toEqual([3, 1, 2])
    expect(moveItem([1, 2, 3], 9, 0)).toEqual([1, 2, 3])
  })
})

describe('BookmarksSection', () => {
  it('opens a favourite and marks bookmarks of missing remotes as unavailable without crashing', async () => {
    setup()
    expect(await screen.findByText('Unavailable')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: /Docs/ }))
    const t = useTabsStore.getState()
    expect(t.tabs.find((x) => x.id === t.activeTabId)!.location).toEqual({ remote: 'gdrive', path: 'docs' })

    const before = useTabsStore.getState().tabs.length
    fireEvent.click(screen.getByRole('button', { name: /Old/ }))
    expect(useTabsStore.getState().tabs.length).toBe(before)
  })

  it('reorders through the context menu (Move Down)', async () => {
    const user = userEvent.setup()
    setup()
    const docs = await screen.findByRole('button', { name: /Docs/ })
    await user.pointer({ keys: '[MouseRight]', target: docs })
    await user.click(await screen.findByRole('menuitem', { name: 'Move Down' }))
    await waitFor(() => expect(h.reorderBookmarks).toHaveBeenCalledWith([2, 1, 3]))
  })

  it('reorders with the keyboard (Alt+ArrowUp)', async () => {
    setup()
    const photos = await screen.findByRole('button', { name: /Photos/ })
    fireEvent.keyDown(photos, { key: 'ArrowUp', altKey: true })
    await waitFor(() => expect(h.reorderBookmarks).toHaveBeenCalledWith([2, 1, 3]))
  })

  async function drag(fromId: number, clientY: number) {
    await screen.findByRole('button', { name: /Docs/ })
    const tops: Record<number, number> = { 1: 0, 2: 30, 3: 60 }
    for (const id of [1, 2, 3]) {
      vi.spyOn(screen.getByTestId(`bookmark-${id}`), 'getBoundingClientRect').mockReturnValue({
        top: tops[id]!,
        height: 30,
        bottom: tops[id]! + 30,
        left: 0,
        right: 100,
        width: 100,
        x: 0,
        y: tops[id]!,
        toJSON: () => ({}),
      })
    }
    const handle = screen.getByTestId(`bookmark-${fromId}`).querySelector('[title="Drag to reorder"]')!
    fireEvent.pointerDown(handle, { button: 0, pointerId: 1 })
    fireEvent.pointerMove(handle, { clientY, pointerId: 1 })
    fireEvent.pointerUp(handle, { pointerId: 1 })
  }

  it('dragging down to just above row 3 places the item before it', async () => {
    setup()
    await drag(1, 50) // upper half of row 3 (midpoint 75): insert before row 3
    await waitFor(() => expect(h.reorderBookmarks).toHaveBeenCalledWith([2, 1, 3]))
  })

  it('dragging below the last row appends', async () => {
    setup()
    await drag(1, 100)
    await waitFor(() => expect(h.reorderBookmarks).toHaveBeenCalledWith([2, 3, 1]))
  })

  it('dragging up inserts before the target and a no-op drop does nothing', async () => {
    setup()
    await drag(3, 5)
    await waitFor(() => expect(h.reorderBookmarks).toHaveBeenCalledWith([3, 1, 2]))
    h.reorderBookmarks.mockClear()
    await drag(2, 50) // slot 2 = directly after itself: no change
    expect(h.reorderBookmarks).not.toHaveBeenCalled()
  })

  it('renames inline and removes', async () => {
    const user = userEvent.setup()
    setup()
    const docs = await screen.findByRole('button', { name: /Docs/ })
    await user.pointer({ keys: '[MouseRight]', target: docs })
    await user.click(await screen.findByRole('menuitem', { name: 'Rename' }))
    const input = await screen.findByLabelText('Favourite name')
    await user.clear(input)
    await user.type(input, 'Work docs{Enter}')
    await waitFor(() => expect(h.renameBookmark).toHaveBeenCalledWith(1, 'Work docs'))
    expect(h.renameBookmark).toHaveBeenCalledTimes(1)

    await user.pointer({
      keys: '[MouseRight]',
      target: await screen.findByRole('button', { name: /Photos/ }),
    })
    await user.click(await screen.findByRole('menuitem', { name: 'Remove from Favourites' }))
    await waitFor(() => expect(h.removeBookmark).toHaveBeenCalledWith(2))
  })

  it('does not rename on Escape', async () => {
    setup()
    const docs = await screen.findByRole('button', { name: /Docs/ })
    fireEvent.keyDown(docs, { key: 'F2' })
    const input = await screen.findByLabelText('Favourite name')
    fireEvent.change(input, { target: { value: 'Nope' } })
    fireEvent.keyDown(input, { key: 'Escape' })
    expect(h.renameBookmark).not.toHaveBeenCalled()
  })
})
