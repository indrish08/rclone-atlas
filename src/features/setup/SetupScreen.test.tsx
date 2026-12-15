import { screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { mockIpcModule } from '@/test/mockIpc'
import { renderWithProviders } from '@/test/render'
import type { SetupStatus } from '@/types/ipc'

const m = vi.hoisted(() => ({
  getSetupStatus: vi.fn(),
  retrySetup: vi.fn(),
  setRclonePath: vi.fn(),
  setRcloneConfigPath: vi.fn(),
  unlockConfig: vi.fn(),
  open: vi.fn(),
}))

vi.mock('@/lib/ipc', async (orig) => mockIpcModule(await orig(), m))
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: m.open }))

import { SetupScreen } from './SetupScreen'

const base: SetupStatus = {
  phase: 'rcloneMissing',
  rclone: null,
  configPath: null,
  customExecutable: null,
  customConfigPath: null,
  error: null,
}
const ready: SetupStatus = { ...base, phase: 'ready' }

beforeEach(() => {
  Object.values(m).forEach((f) => f.mockReset())
  m.getSetupStatus.mockResolvedValue(base)
})

describe('SetupScreen', () => {
  it.each(['detecting', 'starting'] as const)('shows compact progress while %s', (phase) => {
    renderWithProviders(<SetupScreen status={{ ...base, phase }} />)
    expect(screen.getByRole('status')).toBeInTheDocument()
    expect(screen.queryByRole('button')).not.toBeInTheDocument()
  })

  it('stopped: offers to start rclone again', async () => {
    const user = userEvent.setup()
    m.retrySetup.mockResolvedValue(ready)
    renderWithProviders(<SetupScreen status={{ ...base, phase: 'stopped' }} />)
    expect(screen.getByText('rclone is stopped')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Start rclone' }))
    expect(m.retrySetup).toHaveBeenCalled()
  })

  it('rcloneMissing: shows copyable install URL, retry and choose executable', async () => {
    const user = userEvent.setup()
    m.retrySetup.mockResolvedValue(ready)
    m.open.mockResolvedValue('/opt/rclone')
    m.setRclonePath.mockResolvedValue(ready)
    renderWithProviders(<SetupScreen status={base} />)

    expect(screen.getByTestId('install-url')).toHaveTextContent('https://rclone.org/install/')
    expect(screen.queryByRole('link')).not.toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Retry' }))
    expect(m.retrySetup).toHaveBeenCalledTimes(1)

    await user.click(screen.getByRole('button', { name: /choose rclone executable/i }))
    await waitFor(() => expect(m.setRclonePath).toHaveBeenCalledWith('/opt/rclone'))
  })

  it('does nothing when the executable picker is cancelled', async () => {
    const user = userEvent.setup()
    m.open.mockResolvedValue(null)
    renderWithProviders(<SetupScreen status={base} />)
    await user.click(screen.getByRole('button', { name: /choose rclone executable/i }))
    await waitFor(() => expect(m.open).toHaveBeenCalled())
    expect(m.setRclonePath).not.toHaveBeenCalled()
  })

  it('needsConfigPassword: unlocks with the typed password and clears the field', async () => {
    const user = userEvent.setup()
    m.unlockConfig.mockResolvedValue(ready)
    renderWithProviders(<SetupScreen status={{ ...base, phase: 'needsConfigPassword' }} />)
    const field = screen.getByLabelText('Configuration password')
    await user.type(field, 's3cret')
    await user.click(screen.getByRole('button', { name: /unlock/i }))
    await waitFor(() => expect(m.unlockConfig).toHaveBeenCalledWith('s3cret'))
    await waitFor(() => expect(field).toHaveValue(''))
  })

  it('needsConfigPassword: shows the error for a wrong password', async () => {
    const user = userEvent.setup()
    m.unlockConfig.mockRejectedValue({ kind: 'authFailed', message: 'Wrong password', retryable: false })
    renderWithProviders(<SetupScreen status={{ ...base, phase: 'needsConfigPassword' }} />)
    await user.type(screen.getByLabelText('Configuration password'), 'x')
    await user.click(screen.getByRole('button', { name: /unlock/i }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Wrong password')
  })

  it('failed: shows the error, Retry and choose config file', async () => {
    const user = userEvent.setup()
    m.retrySetup.mockResolvedValue(ready)
    m.open.mockResolvedValue('/home/me/rclone.conf')
    m.setRcloneConfigPath.mockResolvedValue(ready)
    const status: SetupStatus = {
      ...base,
      phase: 'failed',
      error: { kind: 'invalidConfig', message: 'Config is broken', retryable: false },
    }
    renderWithProviders(<SetupScreen status={status} />)
    expect(screen.getByRole('alert')).toHaveTextContent('Config is broken')
    await user.click(screen.getByRole('button', { name: 'Retry' }))
    expect(m.retrySetup).toHaveBeenCalled()
    await user.click(screen.getByRole('button', { name: /choose config file/i }))
    await waitFor(() => expect(m.setRcloneConfigPath).toHaveBeenCalledWith('/home/me/rclone.conf'))
  })
})
