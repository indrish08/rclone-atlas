import { useVirtualizer } from '@tanstack/react-virtual'
import { ArrowDown, ArrowUp } from 'lucide-react'
import { useEffect, useRef, type KeyboardEvent, type MouseEvent, type PointerEvent } from 'react'

import { formatBytes } from '@/lib/bytes'
import { cn } from '@/lib/utils'
import type { FileEntry } from '@/types/ipc'

import { EntryIcon } from './fileKind'
import { kindLabel } from './kinds'
import {
  MAX_COLUMN,
  MIN_COLUMN,
  ROW_HEIGHT,
  formatDate,
  type ColumnWidths,
  type SortKey,
  type SortState,
} from './model'

const gridTemplate = (w: ColumnWidths) => `minmax(160px,1fr) ${w.size}px ${w.kind}px ${w.modTime}px`

const COLUMNS: { key: SortKey; label: string; resizable: keyof ColumnWidths | null; align?: 'right' }[] = [
  { key: 'name', label: 'Name', resizable: null },
  { key: 'size', label: 'Size', resizable: 'size', align: 'right' },
  { key: 'kind', label: 'Kind', resizable: 'kind' },
  { key: 'modTime', label: 'Date Modified', resizable: 'modTime' },
]

function ResizeHandle({
  width,
  onResize,
  onCommit,
  label,
}: {
  width: number
  onResize: (w: number) => void
  onCommit: () => void
  label: string
}) {
  const start = useRef<{ x: number; w: number } | null>(null)
  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={`Resize ${label} column`}
      className="absolute inset-y-0 left-0 w-2 -translate-x-1 cursor-col-resize touch-none hover:bg-border"
      onPointerDown={(e: PointerEvent<HTMLDivElement>) => {
        e.preventDefault()
        e.currentTarget.setPointerCapture?.(e.pointerId)
        start.current = { x: e.clientX, w: width }
      }}
      onPointerMove={(e) => {
        const s = start.current
        if (s) onResize(Math.min(MAX_COLUMN, Math.max(MIN_COLUMN, s.w + (s.x - e.clientX))))
      }}
      onPointerUp={() => {
        if (start.current) onCommit()
        start.current = null
      }}
      onPointerCancel={() => (start.current = null)}
      onClick={(e) => e.stopPropagation()}
    />
  )
}

export interface FileListProps {
  entries: FileEntry[]
  selected: ReadonlySet<string>
  focusPath: string | null
  cutPaths: ReadonlySet<string>
  sort: SortState
  widths: ColumnWidths
  onSort: (key: SortKey) => void
  onResize: (key: keyof ColumnWidths, width: number) => void
  onResizeCommit: () => void
  onRowClick: (index: number, e: MouseEvent) => void
  onRowContextMenu: (index: number) => void
  onRowOpen: (index: number) => void
  onBackgroundClick: () => void
  onKeyNavigate: (index: number, shift: boolean) => void
  onEnter: () => void
}

/** Virtualised, sortable, resizable file table (Name / Size / Kind / Date Modified). */
export function FileList(props: FileListProps) {
  const { entries, selected, focusPath, cutPaths, sort, widths } = props
  const scrollRef = useRef<HTMLDivElement>(null)
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: entries.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 12,
    getItemKey: (i) => entries[i]!.path,
  })

  const focusIndex = focusPath ? entries.findIndex((e) => e.path === focusPath) : -1
  useEffect(() => {
    if (focusIndex >= 0) virtualizer.scrollToIndex(focusIndex, { align: 'auto' })
    // Only when the focused row changes (keyboard / click), not on every refresh.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusPath])

  const template = gridTemplate(widths)

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return
    const page = Math.max(1, Math.floor((scrollRef.current?.clientHeight ?? 0) / ROW_HEIGHT) - 1)
    const cur = focusIndex
    let next: number
    switch (e.key) {
      case 'ArrowDown':
        next = cur < 0 ? 0 : cur + 1
        break
      case 'ArrowUp':
        next = cur < 0 ? entries.length - 1 : cur - 1
        break
      case 'Home':
        next = 0
        break
      case 'End':
        next = entries.length - 1
        break
      case 'PageDown':
        next = cur < 0 ? page : cur + page
        break
      case 'PageUp':
        next = cur < 0 ? 0 : cur - page
        break
      case 'Enter':
        e.preventDefault()
        props.onEnter()
        return
      default:
        return
    }
    e.preventDefault()
    if (entries.length) props.onKeyNavigate(Math.max(0, Math.min(entries.length - 1, next)), e.shiftKey)
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div
        role="row"
        className="grid h-6 shrink-0 border-b border-border text-xs text-muted-foreground [scrollbar-gutter:stable] overflow-hidden"
        style={{ gridTemplateColumns: template }}
      >
        {COLUMNS.map((c) => {
          const active = sort.key === c.key
          return (
            <div
              key={c.key}
              role="columnheader"
              aria-sort={active ? (sort.dir === 'asc' ? 'ascending' : 'descending') : 'none'}
              className="relative flex min-w-0"
            >
              {c.resizable && (
                <ResizeHandle
                  label={c.label}
                  width={widths[c.resizable]}
                  onResize={(w) => props.onResize(c.resizable!, w)}
                  onCommit={props.onResizeCommit}
                />
              )}
              <button
                type="button"
                className={cn(
                  'flex min-w-0 flex-1 items-center gap-1 px-2 hover:text-foreground',
                  c.align === 'right' && 'justify-end',
                  active && 'text-foreground',
                )}
                onClick={() => props.onSort(c.key)}
              >
                <span className="truncate">{c.label}</span>
                {active &&
                  (sort.dir === 'asc' ? <ArrowUp className="size-3" /> : <ArrowDown className="size-3" />)}
              </button>
            </div>
          )
        })}
      </div>
      <div
        ref={scrollRef}
        role="listbox"
        aria-multiselectable
        aria-label="Files"
        tabIndex={0}
        className="min-h-0 flex-1 overflow-auto outline-none [scrollbar-gutter:stable]"
        onKeyDown={onKeyDown}
        onClick={(e) => {
          if (!(e.target as HTMLElement).closest('[role="option"]')) props.onBackgroundClick()
        }}
      >
        <div className="relative w-full" style={{ height: virtualizer.getTotalSize() }}>
          {virtualizer.getVirtualItems().map((v) => {
            const entry = entries[v.index]!
            const isSelected = selected.has(entry.path)
            return (
              <div
                key={v.key}
                role="option"
                aria-selected={isSelected}
                data-path={entry.path}
                className={cn(
                  'absolute top-0 left-0 grid w-full cursor-default items-center text-[13px] select-none',
                  isSelected ? 'bg-selection text-selection-foreground' : 'hover:bg-muted/60',
                  entry.path === focusPath && 'outline-1 -outline-offset-1 outline-ring',
                  cutPaths.has(entry.path) && 'opacity-50',
                )}
                style={{
                  height: ROW_HEIGHT,
                  transform: `translateY(${v.start}px)`,
                  gridTemplateColumns: template,
                }}
                onClick={(e) => props.onRowClick(v.index, e)}
                onDoubleClick={() => props.onRowOpen(v.index)}
                onContextMenu={() => props.onRowContextMenu(v.index)}
              >
                <div className="flex min-w-0 items-center gap-2 px-2">
                  <EntryIcon
                    entry={entry}
                    className={cn(
                      'size-4 shrink-0',
                      !isSelected && (entry.isDir ? 'text-primary' : 'text-muted-foreground'),
                    )}
                  />
                  <span className="truncate">{entry.name}</span>
                </div>
                <div className="truncate px-2 text-right tabular-nums">{formatBytes(entry.size)}</div>
                <div className="truncate px-2">{kindLabel(entry)}</div>
                <div className="truncate px-2 tabular-nums">{formatDate(entry.modTime)}</div>
              </div>
            )
          })}
        </div>
      </div>
    </div>
  )
}
