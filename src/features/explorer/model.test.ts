import { describe, expect, it } from 'vitest'

import type { FileEntry } from '@/types/ipc'

import {
  EMPTY_SELECTION,
  filterEntries,
  pruneSelection,
  selectAll,
  selectByClick,
  selectByKeyboard,
  sortEntries,
} from './model'

const e = (name: string, over: Partial<FileEntry> = {}): FileEntry => ({
  name,
  path: name,
  isDir: false,
  size: 1,
  modTime: 1,
  mimeType: null,
  providerId: null,
  ...over,
})

const entries = [
  e('b.txt', { size: 5, modTime: 300 }),
  e('Zed', { isDir: true, size: null, modTime: null }),
  e('a10.txt', { size: 50, modTime: 100 }),
  e('a2.txt', { size: null, modTime: null }),
  e('alpha', { isDir: true, size: null }),
]
const names = (xs: FileEntry[]) => xs.map((x) => x.name)

describe('sortEntries', () => {
  it('keeps folders first and sorts names naturally', () => {
    expect(names(sortEntries(entries, { key: 'name', dir: 'asc' }))).toEqual([
      'alpha',
      'Zed',
      'a2.txt',
      'a10.txt',
      'b.txt',
    ])
    expect(names(sortEntries(entries, { key: 'name', dir: 'desc' }))).toEqual([
      'Zed',
      'alpha',
      'b.txt',
      'a10.txt',
      'a2.txt',
    ])
  })
  it('sorts by size with unknown sizes lowest, and by date', () => {
    expect(names(sortEntries(entries, { key: 'size', dir: 'asc' })).slice(2)).toEqual([
      'a2.txt',
      'b.txt',
      'a10.txt',
    ])
    expect(names(sortEntries(entries, { key: 'modTime', dir: 'desc' })).slice(2)).toEqual([
      'b.txt',
      'a10.txt',
      'a2.txt',
    ])
  })
})

describe('filterEntries', () => {
  it('filters case-insensitively and hides dotfiles unless asked', () => {
    const list = [e('Report.pdf'), e('.hidden'), e('notes.txt')]
    expect(names(filterEntries(list, 'REP', false))).toEqual(['Report.pdf'])
    expect(names(filterEntries(list, '', false))).toEqual(['Report.pdf', 'notes.txt'])
    expect(names(filterEntries(list, '', true))).toHaveLength(3)
  })
})

describe('selection model', () => {
  const list = ['a', 'b', 'c', 'd', 'e'].map((n) => e(n))
  const none = { ctrl: false, shift: false }

  it('click, ctrl-toggle, shift-range', () => {
    let m = selectByClick(EMPTY_SELECTION, list, 1, none)
    expect([...m.selected]).toEqual(['b'])
    m = selectByClick(m, list, 3, { ctrl: true, shift: false })
    expect([...m.selected].sort()).toEqual(['b', 'd'])
    m = selectByClick(m, list, 1, { ctrl: true, shift: false })
    expect([...m.selected]).toEqual(['d'])
    m = selectByClick(m, list, 0, none)
    m = selectByClick(m, list, 3, { ctrl: false, shift: true })
    expect([...m.selected].sort()).toEqual(['a', 'b', 'c', 'd'])
    expect(m.anchor).toBe('a')
  })

  it('keyboard moves and extends', () => {
    let m = selectByKeyboard(EMPTY_SELECTION, list, 0, false)
    m = selectByKeyboard(m, list, 2, true)
    expect([...m.selected].sort()).toEqual(['a', 'b', 'c'])
    m = selectByKeyboard(m, list, 99, false)
    expect([...m.selected]).toEqual(['e'])
  })

  it('select all and prune by path', () => {
    const m = selectAll(list, EMPTY_SELECTION)
    expect(m.selected.size).toBe(5)
    const pruned = pruneSelection(m, list.slice(0, 2))
    expect([...pruned.selected]).toEqual(['a', 'b'])
    expect(pruneSelection(pruned, list.slice(0, 2))).toBe(pruned)
  })
})
