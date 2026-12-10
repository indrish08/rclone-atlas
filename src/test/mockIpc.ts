// Test helper: replace `api` command implementations per test.
//   vi.mock('@/lib/ipc', async (orig) => mockIpcModule(await orig(), { listRemotes: async () => [] }))
import { vi } from 'vitest'

import type { Api } from '@/lib/ipc'

type IpcModule = typeof import('@/lib/ipc')

export function mockIpcModule(actual: IpcModule, overrides: Partial<Api>): IpcModule {
  const api = { ...actual.api } as Record<string, unknown>
  for (const key of Object.keys(api)) {
    api[key] = vi.fn(async () => {
      throw { kind: 'internal', message: `unmocked command ${key}`, retryable: false }
    })
  }
  Object.assign(api, overrides)
  return { ...actual, api: api as Api, onEvent: vi.fn(async () => () => {}) as IpcModule['onEvent'] }
}
