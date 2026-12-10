import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { CacheSettings } from '@/features/cache/CacheSettings'
import { choiceToTtl, parseCustomMinutes, ttlToChoice } from '@/features/cache/ttl'
import { useTabsStore } from '@/stores/tabs'
import type { Preferences } from '@/types/ipc'

const h = vi.hoisted(() => ({
  getPreferences: vi.fn(),
  setPreferences: vi.fn(),
  getCacheStats: vi.fn(),
  clearCache: vi.fn(),
  refreshDirectory: vi.fn(),
  getTempUsage: vi.fn(),
  clearTempFiles: vi.fn(),
}))

vi.mock('@/lib/ipc', async (orig) => {
  const { mockIpcModule } = await import('@/test/mockIpc')
  return mockIpcModule(await orig(), h)
})

const prefs: Preferences = {
  theme: 'dark',
  cacheTtl: { mode: 'after', seconds: 900 },
  transferConcurrency: 4,
  rclonePath: null,
  rcloneConfigPath: null,
  tempDir: null,
  tempLimitBytes: 1_000_000,
  tempMaxAgeHours: 24,
  restoreTabs: true,
  showHidden: false,
}

function setup() {
  return render(
    <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>
      <CacheSettings />
    </QueryClientProvider>,
  )
}

beforeEach(() => {
  vi.clearAllMocks()
  h.getPreferences.mockResolvedValue(prefs)
  h.setPreferences.mockImplementation(async (p: Preferences) => p)
  h.getCacheStats.mockResolvedValue({
    directories: 12,
    entries: 345,
    databaseBytes: 2048,
    remotes: [{ remote: 'gdrive', directories: 12, entries: 345, lastRefreshedAt: Date.now() - 3_600_000 }],
  })
  h.clearCache.mockResolvedValue(undefined)
  h.refreshDirectory.mockResolvedValue(undefined)
  h.getTempUsage.mockResolvedValue({ directory: '/tmp/x', bytes: 5120, files: 2, limitBytes: 1_000_000 })
  h.clearTempFiles.mockResolvedValue({ directory: '/tmp/x', bytes: 0, files: 0, limitBytes: 1_000_000 })
  useTabsStore.getState().openLocation({ remote: 'gdrive', path: 'docs' })
})

describe('ttl mapping', () => {
  it('maps presets, custom, always and manual both ways', () => {
    expect(ttlToChoice({ mode: 'after', seconds: 900 })).toBe('900')
    expect(ttlToChoice({ mode: 'after', seconds: 7 * 60 })).toBe('custom')
    expect(ttlToChoice({ mode: 'always' })).toBe('always')
    expect(choiceToTtl('3600')).toEqual({ mode: 'after', seconds: 3600 })
    expect(choiceToTtl('manual')).toEqual({ mode: 'manual' })
    expect(parseCustomMinutes('0')).toBeNull()
    expect(parseCustomMinutes('12')).toBe(12)
    expect(parseCustomMinutes('1.5')).toBeNull()
  })
})

describe('CacheSettings', () => {
  it('shows stats and the per-remote table', async () => {
    setup()
    expect(await screen.findByText(/12 folders, 345 entries/)).toBeInTheDocument()
    expect(screen.getByRole('cell', { name: 'gdrive' })).toBeInTheDocument()
    expect(await screen.findByText(/5\.0 KB in 2 files/)).toBeInTheDocument()
  })

  it('clear-all requires confirmation and then sends confirmed:true', async () => {
    setup()
    await screen.findByText(/12 folders/)
    fireEvent.click(screen.getByRole('button', { name: 'Clear all cache…' }))
    expect(h.clearCache).not.toHaveBeenCalled()
    expect(await screen.findByText(/files on the remotes are not\s+affected/)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(h.clearCache).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: 'Clear all cache…' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Clear all cache' }))
    await waitFor(() => expect(h.clearCache).toHaveBeenCalledWith({ type: 'all', confirmed: true }))
  })

  it('clears per remote and current directory, refreshes, and clears temp files', async () => {
    setup()
    await screen.findByText(/12 folders/)
    fireEvent.click(screen.getByRole('button', { name: 'Clear cache for gdrive' }))
    await waitFor(() => expect(h.clearCache).toHaveBeenCalledWith({ type: 'remote', remote: 'gdrive' }))
    fireEvent.click(screen.getByRole('button', { name: 'Clear current folder cache' }))
    await waitFor(() =>
      expect(h.clearCache).toHaveBeenCalledWith({
        type: 'directory',
        location: { remote: 'gdrive', path: 'docs' },
      }),
    )
    fireEvent.click(screen.getByRole('button', { name: 'Refresh current folder' }))
    await waitFor(() => expect(h.refreshDirectory).toHaveBeenCalledWith({ remote: 'gdrive', path: 'docs' }))
    fireEvent.click(screen.getByRole('button', { name: 'Clear temporary downloads' }))
    await waitFor(() => expect(h.clearTempFiles).toHaveBeenCalledWith(null))
  })
})
