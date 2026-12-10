import { toBigInt } from '@/lib/bytes'
import type { FileEntry } from '@/types/ipc'

/** Sum of known sizes (exact, bigint) and how many entries had no size. */
export function summarize(entries: readonly FileEntry[]) {
  let total = 0n
  let unknown = 0
  let folders = 0
  for (const e of entries) {
    if (e.isDir) folders++
    if (e.size === null) unknown++
    else total += toBigInt(e.size)
  }
  return { total, unknown, folders, files: entries.length - folders }
}
