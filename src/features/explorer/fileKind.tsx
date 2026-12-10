import { createElement } from 'react'

import type { FileEntry } from '@/types/ipc'

import { iconFor } from './kinds'

export function EntryIcon({ entry, className }: { entry: FileEntry; className?: string }) {
  return createElement(iconFor(entry), { className, 'aria-hidden': true })
}
