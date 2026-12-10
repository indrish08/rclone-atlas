import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'

import { InfoPanel } from '@/features/info/InfoPanel'
import { summarize } from '@/features/info/summary'
import { useSelectionStore } from '@/stores/selection'
import { useTabsStore } from '@/stores/tabs'
import type { FileEntry } from '@/types/ipc'

const entry = (name: string, over: Partial<FileEntry> = {}): FileEntry => ({
  name,
  path: `dir/${name}`,
  isDir: false,
  size: 1024,
  modTime: 1_700_000_000_000,
  mimeType: 'text/plain',
  providerId: 'ID-1',
  ...over,
})

beforeEach(() => {
  useTabsStore.getState().openLocation({ remote: 'gdrive', path: 'dir' })
})

function setup() {
  return render(
    <QueryClientProvider client={new QueryClient()}>
      <InfoPanel />
    </QueryClientProvider>,
  )
}

describe('InfoPanel', () => {
  it('shows single entry details as plain text', () => {
    useSelectionStore.setState({ selected: [entry('<img src=x onerror=alert(1)>.txt')] })
    const { container } = setup()
    expect(screen.getByText('<img src=x onerror=alert(1)>.txt')).toBeInTheDocument()
    expect(container.querySelector('img')).toBeNull()
    expect(screen.getByText('gdrive:dir/<img src=x onerror=alert(1)>.txt')).toBeInTheDocument()
    expect(screen.getByText('text/plain')).toBeInTheDocument()
    expect(screen.getByText('ID-1')).toBeInTheDocument()
    expect(screen.getByText('1.0 KB')).toBeInTheDocument()
  })

  it('summarises a multi-selection with total known size', () => {
    useSelectionStore.setState({
      selected: [entry('a'), entry('b', { size: '3072' }), entry('d', { isDir: true, size: null })],
    })
    setup()
    expect(screen.getByText('3 items (2 files, 1 folder)')).toBeInTheDocument()
    expect(screen.getByText('4.0 KB (1 without a known size)')).toBeInTheDocument()
  })

  it('sums exactly beyond 2^53', () => {
    const s = summarize([entry('a', { size: '9007199254740993' }), entry('b', { size: 1 })])
    expect(s.total).toBe(9007199254740994n)
  })

  it('says nothing is selected', () => {
    useSelectionStore.setState({ selected: [] })
    setup()
    expect(screen.getByText(/Nothing selected/)).toBeInTheDocument()
  })
})
