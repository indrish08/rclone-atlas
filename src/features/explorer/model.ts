import { toApproxNumber } from '@/lib/bytes'
import type { FileEntry } from '@/types/ipc'

import { kindLabel } from './kinds'

export type SortKey = 'name' | 'size' | 'kind' | 'modTime'
export interface SortState {
  key: SortKey
  dir: 'asc' | 'desc'
}

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })

/** Sort with folders always first; stable on name as tiebreaker. */
export function sortEntries(entries: FileEntry[], sort: SortState): FileEntry[] {
  const sign = sort.dir === 'asc' ? 1 : -1
  const cmp = (a: FileEntry, b: FileEntry): number => {
    switch (sort.key) {
      case 'name':
        return collator.compare(a.name, b.name)
      case 'size':
        return toApproxNumber(a.size) - toApproxNumber(b.size)
      case 'modTime':
        return (a.modTime ?? -1) - (b.modTime ?? -1)
      case 'kind':
        return collator.compare(kindLabel(a), kindLabel(b))
    }
  }
  return [...entries].sort((a, b) => {
    if (a.isDir !== b.isDir) return a.isDir ? -1 : 1
    return sign * cmp(a, b) || collator.compare(a.name, b.name)
  })
}

export function filterEntries(entries: FileEntry[], filter: string, showHidden: boolean): FileEntry[] {
  const q = filter.trim().toLowerCase()
  return entries.filter(
    (e) => (showHidden || !e.name.startsWith('.')) && (!q || e.name.toLowerCase().includes(q)),
  )
}

// --- selection -------------------------------------------------------------

/** Selection is tracked by path so it survives re-sorting and refreshed listings. */
export interface SelectionModel {
  selected: ReadonlySet<string>
  anchor: string | null
  focus: string | null
}

export const EMPTY_SELECTION: SelectionModel = { selected: new Set(), anchor: null, focus: null }

export interface Modifiers {
  ctrl: boolean
  shift: boolean
}

function range(entries: FileEntry[], fromPath: string | null, toIndex: number): Set<string> {
  const from = fromPath ? entries.findIndex((e) => e.path === fromPath) : -1
  const start = from < 0 ? toIndex : from
  const [lo, hi] = start <= toIndex ? [start, toIndex] : [toIndex, start]
  return new Set(entries.slice(lo, hi + 1).map((e) => e.path))
}

/** Click on row `index` of the visible `entries`. */
export function selectByClick(
  m: SelectionModel,
  entries: FileEntry[],
  index: number,
  mod: Modifiers,
): SelectionModel {
  const entry = entries[index]
  if (!entry) return m
  if (mod.shift)
    return { selected: range(entries, m.anchor, index), anchor: m.anchor ?? entry.path, focus: entry.path }
  if (mod.ctrl) {
    const selected = new Set(m.selected)
    if (!selected.delete(entry.path)) selected.add(entry.path)
    return { selected, anchor: entry.path, focus: entry.path }
  }
  return { selected: new Set([entry.path]), anchor: entry.path, focus: entry.path }
}

/** Keyboard navigation: move focus to `index`; Shift extends from the anchor. */
export function selectByKeyboard(
  m: SelectionModel,
  entries: FileEntry[],
  index: number,
  shift: boolean,
): SelectionModel {
  const entry = entries[Math.max(0, Math.min(entries.length - 1, index))]
  if (!entry) return m
  const i = entries.indexOf(entry)
  if (shift)
    return {
      selected: range(entries, m.anchor ?? m.focus, i),
      anchor: m.anchor ?? m.focus ?? entry.path,
      focus: entry.path,
    }
  return { selected: new Set([entry.path]), anchor: entry.path, focus: entry.path }
}

export function selectAll(entries: FileEntry[], m: SelectionModel): SelectionModel {
  return { selected: new Set(entries.map((e) => e.path)), anchor: m.anchor, focus: m.focus }
}

/** Drop selected paths that no longer exist; returns the same object when nothing changed. */
export function pruneSelection(m: SelectionModel, entries: FileEntry[]): SelectionModel {
  if (m.selected.size === 0 && !m.anchor && !m.focus) return m
  const present = new Set(entries.map((e) => e.path))
  const selected = new Set([...m.selected].filter((p) => present.has(p)))
  const anchor = m.anchor && present.has(m.anchor) ? m.anchor : null
  const focus = m.focus && present.has(m.focus) ? m.focus : null
  if (selected.size === m.selected.size && anchor === m.anchor && focus === m.focus) return m
  return { selected, anchor, focus }
}

// --- columns ---------------------------------------------------------------

export interface ColumnWidths {
  size: number
  kind: number
  modTime: number
}
export const DEFAULT_WIDTHS: ColumnWidths = { size: 90, kind: 140, modTime: 170 }
export const MIN_COLUMN = 60
export const MAX_COLUMN = 480
const STORAGE_KEY = 'atlas.explorer.columns'

export function loadWidths(): ColumnWidths {
  try {
    const raw = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? 'null') as Partial<ColumnWidths> | null
    const pick = (k: keyof ColumnWidths) => {
      const v = raw?.[k]
      return typeof v === 'number' && Number.isFinite(v)
        ? Math.min(MAX_COLUMN, Math.max(MIN_COLUMN, v))
        : DEFAULT_WIDTHS[k]
    }
    return { size: pick('size'), kind: pick('kind'), modTime: pick('modTime') }
  } catch {
    return DEFAULT_WIDTHS
  }
}

export function saveWidths(w: ColumnWidths): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(w))
  } catch {
    // Storage unavailable: widths just won't persist.
  }
}

// --- sort persistence ------------------------------------------------------

const SORT_KEY = 'atlas.explorer.sort'
export const DEFAULT_SORT: SortState = { key: 'name', dir: 'asc' }

export function loadSort(): SortState {
  try {
    const raw = JSON.parse(localStorage.getItem(SORT_KEY) ?? 'null') as Partial<SortState> | null
    const keys: SortKey[] = ['name', 'size', 'kind', 'modTime']
    if (raw && keys.includes(raw.key as SortKey) && (raw.dir === 'asc' || raw.dir === 'desc')) {
      return { key: raw.key as SortKey, dir: raw.dir }
    }
  } catch {
    // fall through to default
  }
  return DEFAULT_SORT
}

export function saveSort(s: SortState): void {
  try {
    localStorage.setItem(SORT_KEY, JSON.stringify(s))
  } catch {
    // ignore
  }
}

// --- formatting --------------------------------------------------------------

export const ROW_HEIGHT = 24

const dateFormat = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' })
export const formatDate = (ms: number | null) => (ms === null ? '—' : dateFormat.format(new Date(ms)))
