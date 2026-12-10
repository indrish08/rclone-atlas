import { QueryClient } from '@tanstack/react-query'
import { describe, expect, it } from 'vitest'

import type { DirectoryListing } from '@/types/ipc'

import { applyListing, applyStatus, dirKey } from './useDirectory'

const location = { remote: 'gd', path: 'a' }
const listing = (generation: number, names: string[]): DirectoryListing => ({
  location,
  entries: names.map((name) => ({
    name,
    path: name,
    isDir: false,
    size: 1,
    modTime: 1,
    mimeType: null,
    providerId: null,
  })),
  state: 'fresh',
  lastRefreshedAt: 10,
  lastAttemptAt: 10,
  generation,
  error: null,
})

describe('directory event patching', () => {
  it('replaces listings with newer generations and ignores stale ones', () => {
    const qc = new QueryClient()
    applyListing(qc, listing(2, ['x']))
    applyListing(qc, listing(1, ['old']))
    expect(qc.getQueryData<DirectoryListing>(dirKey(location))!.entries[0]!.name).toBe('x')
    applyListing(qc, listing(3, ['y']))
    expect(qc.getQueryData<DirectoryListing>(dirKey(location))!.entries[0]!.name).toBe('y')
  })

  it('status updates keep entries, and are ignored without a listing', () => {
    const qc = new QueryClient()
    const status = {
      location,
      state: 'offlineCached' as const,
      lastRefreshedAt: 20,
      generation: 4,
      error: null,
    }
    applyStatus(qc, status)
    expect(qc.getQueryData(dirKey(location))).toBeUndefined()
    applyListing(qc, listing(3, ['y']))
    applyStatus(qc, status)
    const data = qc.getQueryData<DirectoryListing>(dirKey(location))!
    expect(data.state).toBe('offlineCached')
    expect(data.entries).toHaveLength(1)
    expect(data.lastRefreshedAt).toBe(20)
  })
})
