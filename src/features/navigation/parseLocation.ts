import type { RemotePath } from '@/types/ipc'

export type ParseResult = { ok: true; location: RemotePath } | { ok: false; error: string }

/** Parse user-typed `remote:path` into a canonical RemotePath (display text is never trusted). */
export function parseLocation(input: string, knownRemotes?: string[]): ParseResult {
  const text = input.trim()
  const colon = text.indexOf(':')
  if (colon < 0) return { ok: false, error: 'Use the form remote:path' }
  const remote = text.slice(0, colon).trim()
  if (!remote) return { ok: false, error: 'Remote name is missing' }
  if (knownRemotes && !knownRemotes.includes(remote))
    return { ok: false, error: `Unknown remote “${remote}”` }
  const parts = text
    .slice(colon + 1)
    .split('/')
    .filter((p) => p !== '' && p !== '.')
  if (parts.includes('..')) return { ok: false, error: 'Paths cannot contain “..”' }
  if (parts.some((p) => p.includes('\0'))) return { ok: false, error: 'Invalid character in path' }
  return { ok: true, location: { remote, path: parts.join('/') } }
}
