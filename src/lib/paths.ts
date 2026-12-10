import type { RemotePath } from '@/types/ipc'

// Remote path helpers. Mirror RemotePath semantics in Rust: '/'-separated,
// canonical, case and Unicode preserved, '' = root. Never apply OS path rules.

export function rootOf(remote: string): RemotePath {
  return { remote, path: '' }
}

export function joinPath(dir: RemotePath, name: string): RemotePath {
  return { remote: dir.remote, path: dir.path ? `${dir.path}/${name}` : name }
}

export function parentOf(loc: RemotePath): RemotePath | null {
  if (!loc.path) return null
  const i = loc.path.lastIndexOf('/')
  return { remote: loc.remote, path: i < 0 ? '' : loc.path.slice(0, i) }
}

export function baseName(loc: RemotePath): string {
  if (!loc.path) return loc.remote
  const i = loc.path.lastIndexOf('/')
  return i < 0 ? loc.path : loc.path.slice(i + 1)
}

export function samePath(a: RemotePath | null | undefined, b: RemotePath | null | undefined): boolean {
  return !!a && !!b && a.remote === b.remote && a.path === b.path
}

/** Stable key for maps and React Query: `remote:path`. */
export function pathKey(loc: RemotePath): string {
  return `${loc.remote}:${loc.path}`
}

/** Breadcrumb segments from root to `loc`. */
export function segments(loc: RemotePath): RemotePath[] {
  const out: RemotePath[] = [rootOf(loc.remote)]
  if (!loc.path) return out
  let acc = ''
  for (const part of loc.path.split('/')) {
    acc = acc ? `${acc}/${part}` : part
    out.push({ remote: loc.remote, path: acc })
  }
  return out
}

/** Display form `remote:path`. Display only — never parsed back. */
export function displayPath(loc: RemotePath): string {
  return `${loc.remote}:${loc.path}`
}
