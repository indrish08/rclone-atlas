import { screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { mockIpcModule } from '@/test/mockIpc'
import { renderWithProviders } from '@/test/render'
import { useUiStore } from '@/stores/ui'
import type { Preferences } from '@/types/ipc'

const m = vi.hoisted(() => ({
  getPreferences: vi.fn(),
  setPreferences: vi.fn(),
  getSetupStatus: vi.fn(),
  retrySetup: vi.fn(),
  open: vi.fn(),
}))

vi.mock('@/lib/ipc', async (orig) => mockIpcModule(await orig(), m))
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: m.open }))
vi.mock('@/features/cache/CacheSettings', () => ({ CacheSettings: () => <div>cache-settings-slot</div> }))

import { SettingsView } from './SettingsView'
import { parseNumericFields } from './validation'

const prefs: Preferences = {
  theme: 'system',
  cacheTtl: { mode: 'manual' },
  transferConcurrency: 4,
  rclonePath: null,
  rcloneConfigPath: null,
  tempDir: null,
  tempLimitBytes: 5 * 1024 ** 3,
  tempMaxAgeHours: 24,
  restoreTabs: true,
  showHidden: false,
}

beforeEach(() => {
  Object.values(m).forEach((f) => f.mockReset())
  m.getPreferences.mockResolvedValue(prefs)
  m.setPreferences.mockImplementation(async (p: Preferences) => p)
  m.getSetupStatus.mockResolvedValue({
    phase: 'ready',
    rclone: { executable: '/usr/bin/rclone', version: 'v1.60.1', supported: true },
    configPath: '/home/me/.config/rclone/rclone.conf',
    customExecutable: null,
    customConfigPath: null,
    error: null,
  })
  useUiStore.setState({ settingsOpen: true, settingsSection: 'general' })
})

describe('parseNumericFields', () => {
  const ok = { concurrency: '3', tempLimitGiB: '2', tempMaxAgeHours: '12' }
  it('parses valid input to preference units', () => {
    const r = parseNumericFields(ok)
    expect(r).toEqual({
      ok: true,
      patch: { transferConcurrency: 3, tempLimitBytes: 2 * 1024 ** 3, tempMaxAgeHours: 12 },
    })
  })
  it.each(['0', '9', '2.5', '', 'abc'])('rejects concurrency %j', (v) => {
    const r = parseNumericFields({ ...ok, concurrency: v })
    expect(r.ok).toBe(false)
  })
  it('rejects bad limit and age', () => {
    const r = parseNumericFields({ ...ok, tempLimitGiB: '0', tempMaxAgeHours: '0' })
    expect(r.ok === false && Object.keys(r.errors)).toEqual(['tempLimitGiB', 'tempMaxAgeHours'])
  })
})

describe('SettingsView (untouched numeric fields)', () => {
  it('does not rewrite a non-round temp limit when only another setting changes', async () => {
    const user = userEvent.setup()
    const odd = { ...prefs, tempLimitBytes: 1_000_000_000 }
    m.getPreferences.mockResolvedValue(odd)
    renderWithProviders(<SettingsView />)
    await user.click(await screen.findByRole('switch', { name: 'Show hidden files' }))
    await user.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(m.setPreferences).toHaveBeenCalledWith({ ...odd, showHidden: true }))
  })
})

describe('SettingsView', () => {
  it('saves only the changed general preferences, merged over the stored ones', async () => {
    const user = userEvent.setup()
    renderWithProviders(<SettingsView />)
    const hidden = await screen.findByRole('switch', { name: 'Show hidden files' })
    const save = screen.getByRole('button', { name: 'Save' })
    expect(save).toBeDisabled()
    await user.click(hidden)
    await user.click(save)
    await waitFor(() => expect(m.setPreferences).toHaveBeenCalledWith({ ...prefs, showHidden: true }))
    expect(await screen.findByText('Saved')).toBeInTheDocument()
  })

  it('validates transfer fields inline and does not save invalid values', async () => {
    const user = userEvent.setup()
    useUiStore.setState({ settingsSection: 'transfers' })
    renderWithProviders(<SettingsView />)
    const field = await screen.findByLabelText('Simultaneous transfers')
    await user.clear(field)
    await user.type(field, '12')
    await user.click(screen.getByRole('button', { name: 'Save' }))
    expect(await screen.findByText(/whole number from 1 to 8/i)).toBeInTheDocument()
    expect(m.setPreferences).not.toHaveBeenCalled()

    await user.clear(field)
    await user.type(field, '6')
    await user.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(m.setPreferences).toHaveBeenCalledWith({ ...prefs, transferConcurrency: 6 }))
  })

  it('shows a backend validation error inline', async () => {
    const user = userEvent.setup()
    m.setPreferences.mockRejectedValue({
      kind: 'invalidInput',
      message: 'Temp dir is not writable',
      retryable: false,
    })
    renderWithProviders(<SettingsView />)
    await user.click(await screen.findByRole('switch', { name: 'Restore tabs on launch' }))
    await user.click(screen.getByRole('button', { name: 'Save' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Temp dir is not writable')
  })

  it('picks a temp directory via the dialog', async () => {
    const user = userEvent.setup()
    m.open.mockResolvedValue('/mnt/scratch')
    useUiStore.setState({ settingsSection: 'transfers' })
    renderWithProviders(<SettingsView />)
    await screen.findByLabelText('Simultaneous transfers')
    await user.click(screen.getAllByRole('button', { name: 'Choose…' })[0]!)
    await user.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(m.setPreferences).toHaveBeenCalledWith({ ...prefs, tempDir: '/mnt/scratch' }))
  })

  it('does not claim temp settings need a restart', async () => {
    useUiStore.setState({ settingsSection: 'transfers' })
    renderWithProviders(<SettingsView />)
    await screen.findByLabelText('Simultaneous transfers')
    expect(screen.queryByText(/Applies after restart/)).not.toBeInTheDocument()
  })

  it('embeds CacheSettings and shows rclone status', async () => {
    const user = userEvent.setup()
    useUiStore.setState({ settingsSection: 'cache' })
    renderWithProviders(<SettingsView />)
    expect(await screen.findByText('cache-settings-slot')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'rclone' }))
    expect(await screen.findByText('v1.60.1')).toBeInTheDocument()
    expect(screen.getByText('/usr/bin/rclone')).toBeInTheDocument()
    expect(screen.getByText('Running')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Retry' }))
    expect(m.retrySetup).toHaveBeenCalled()
  })

  it('labels a stopped rclone as Stopped', async () => {
    const user = userEvent.setup()
    m.getSetupStatus.mockResolvedValue({
      phase: 'stopped',
      rclone: null,
      configPath: null,
      customExecutable: null,
      customConfigPath: null,
      error: null,
    })
    useUiStore.setState({ settingsSection: 'cache' })
    renderWithProviders(<SettingsView />)
    await user.click(await screen.findByRole('button', { name: 'rclone' }))
    expect(await screen.findByText('Stopped')).toBeInTheDocument()
  })

  it('stores reduce transparency locally (not in backend preferences)', async () => {
    const user = userEvent.setup()
    localStorage.clear()
    useUiStore.setState({ settingsSection: 'appearance', reduceTransparency: false })
    renderWithProviders(<SettingsView />)
    await user.click(await screen.findByRole('switch', { name: 'Reduce transparency' }))
    expect(localStorage.getItem('atlas.reduceTransparency')).toBe('true')
    expect(m.setPreferences).not.toHaveBeenCalled()
  })
})
