import type { ScopeChoice, SearchFilters } from '@/features/search/searchStore'
import type { CacheSearchQuery, RemotePath, SearchScope } from '@/types/ipc'

export const RESULT_LIMIT = 500
const MB = 1024 * 1024
const DAY_MS = 24 * 60 * 60 * 1000

/** Resolve the UI scope choice; folder/remote scopes need an open location. */
export function resolveScope(choice: ScopeChoice, location: RemotePath | null): SearchScope {
  if (choice === 'directory' && location) return { type: 'directory', location }
  if (choice === 'remote' && location) return { type: 'remote', remote: location.remote }
  return { type: 'all' }
}

export function parseExtensions(raw: string): string[] {
  const out = raw
    .split(/[\s,;]+/)
    .map((e) =>
      e
        .replace(/^\*?\./, '')
        .trim()
        .toLowerCase(),
    )
    .filter(Boolean)
  return [...new Set(out)]
}

function parseMb(raw: string): number | null {
  if (raw.trim() === '') return null
  const n = Number(raw)
  return Number.isFinite(n) && n >= 0 ? Math.round(n * MB) : null
}

function parseDay(raw: string): number | null {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(raw)) return null
  const [y, m, d] = raw.split('-').map(Number) as [number, number, number]
  return new Date(y, m - 1, d).getTime()
}

export function hasActiveFilters(f: SearchFilters): boolean {
  return f.kind !== 'any' || parseExtensions(f.extensions).length > 0
}

export function buildCacheQuery(text: string, scope: SearchScope, f: SearchFilters): CacheSearchQuery {
  const after = parseDay(f.modifiedAfter)
  const beforeDay = parseDay(f.modifiedBefore)
  return {
    text: text.trim(),
    scope,
    kind: f.kind,
    extensions: parseExtensions(f.extensions),
    minSize: parseMb(f.minSizeMb),
    maxSize: parseMb(f.maxSizeMb),
    modifiedAfter: after,
    // inclusive end of the chosen day
    modifiedBefore: beforeDay === null ? null : beforeDay + DAY_MS - 1,
    limit: RESULT_LIMIT,
  }
}
