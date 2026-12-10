import { FolderIcon, GripVerticalIcon, TriangleAlertIcon } from 'lucide-react'
import { useRef, useState } from 'react'

import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuTrigger,
} from '@/components/ui/context-menu'
import { Input } from '@/components/ui/input'
import { moveItem, useBookmarks } from '@/features/bookmarks/useBookmarks'
import { RemoteIcon } from '@/features/remotes/RemoteIcon'
import { useRemotes } from '@/hooks/useRemotes'
import { toErrorDto } from '@/lib/ipc'
import { displayPath } from '@/lib/paths'
import { cn } from '@/lib/utils'
import { useTabsStore } from '@/stores/tabs'
import type { Bookmark } from '@/types/ipc'

export function BookmarksSection() {
  const { query, rename, remove, reorder } = useBookmarks()
  const { data: remotes } = useRemotes()
  const [renamingId, setRenamingId] = useState<number | null>(null)
  const [draft, setDraft] = useState('')
  const [drag, setDrag] = useState<{ id: number; overIndex: number } | null>(null)
  const rows = useRef(new Map<number, HTMLLIElement>())
  // Guards against Enter/Escape followed by the blur of the unmounting input.
  const renamingRef = useRef<number | null>(null)

  const bookmarks = query.data ?? []
  const ids = bookmarks.map((b) => b.id)
  const remoteByName = new Map(remotes?.map((r) => [r.name, r]))
  // Only judge availability once the remote list is known.
  const isUnavailable = (b: Bookmark) => remotes !== undefined && !remoteByName.has(b.location.remote)

  const open = (b: Bookmark, newTab: boolean) => {
    if (isUnavailable(b)) return
    useTabsStore.getState().openLocation(b.location, { newTab })
  }
  const move = (index: number, delta: number) => {
    const next = moveItem(ids, index, index + delta)
    if (next.some((id, i) => id !== ids[i])) reorder.mutate(next)
  }
  const startRename = (b: Bookmark) => {
    setDraft(b.name)
    renamingRef.current = b.id
    setRenamingId(b.id)
  }
  const commitRename = (b: Bookmark) => {
    if (renamingRef.current !== b.id) return
    renamingRef.current = null
    const name = draft.trim()
    setRenamingId(null)
    if (name && name !== b.name) rename.mutate({ id: b.id, name })
  }

  // Insertion slot 0..n: the new position is "before row slot"; n = after the last row.
  const slotAt = (clientY: number): number => {
    for (let i = 0; i < ids.length; i++) {
      const rect = rows.current.get(ids[i]!)?.getBoundingClientRect()
      if (rect && clientY < rect.top + rect.height / 2) return i
    }
    return ids.length
  }
  const finishDrag = () => {
    if (!drag) return
    const from = ids.indexOf(drag.id)
    setDrag(null)
    // Removing the dragged row shifts later rows up by one.
    const to = drag.overIndex > from ? drag.overIndex - 1 : drag.overIndex
    if (from >= 0 && to !== from) reorder.mutate(moveItem(ids, from, to))
  }

  const mutationError = [rename, remove, reorder].map((m) => m.error).find(Boolean)

  return (
    <section aria-label="Favourites" className="flex flex-col gap-0.5 px-2 py-1">
      <h2 className="px-1 pb-0.5 text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
        Favourites
      </h2>
      {query.error && (
        <p className="px-1 text-xs text-destructive">
          Could not load favourites: {toErrorDto(query.error).message}
        </p>
      )}
      {mutationError && <p className="px-1 text-xs text-destructive">{toErrorDto(mutationError).message}</p>}
      {query.data && bookmarks.length === 0 && (
        <p className="px-1 text-xs text-muted-foreground">
          Add a remote or folder to Favourites for quick access.
        </p>
      )}
      <ul className="flex flex-col gap-px">
        {bookmarks.map((b, index) => {
          const unavailable = isUnavailable(b)
          const renaming = renamingId === b.id
          const dragFrom = drag ? ids.indexOf(drag.id) : -1
          const meaningful = drag !== null && drag.overIndex !== dragFrom && drag.overIndex !== dragFrom + 1
          const markTop = meaningful && drag.overIndex === index
          const markBottom = meaningful && drag.overIndex === ids.length && index === ids.length - 1
          return (
            <li
              key={b.id}
              ref={(el) => {
                if (el) rows.current.set(b.id, el)
                else rows.current.delete(b.id)
              }}
              data-testid={`bookmark-${b.id}`}
              className={cn(
                drag?.id === b.id && 'opacity-50',
                markTop && 'border-t-2 border-primary',
                markBottom && 'border-b-2 border-primary',
              )}
            >
              <ContextMenu>
                <ContextMenuTrigger asChild>
                  <div
                    className="group flex items-center gap-1 rounded-md px-0.5 hover:bg-muted"
                    onKeyDown={(e) => {
                      if (renaming) return
                      if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
                        e.preventDefault()
                        move(index, e.key === 'ArrowUp' ? -1 : 1)
                      } else if (e.key === 'F2') {
                        e.preventDefault()
                        startRename(b)
                      } else if (e.key === 'Delete') {
                        remove.mutate(b.id)
                      }
                    }}
                  >
                    <span
                      role="presentation"
                      aria-hidden
                      title="Drag to reorder"
                      className="cursor-grab touch-none text-muted-foreground opacity-0 group-hover:opacity-70"
                      onPointerDown={(e) => {
                        if (e.button !== 0) return
                        e.currentTarget.setPointerCapture?.(e.pointerId)
                        setDrag({ id: b.id, overIndex: index })
                      }}
                      onPointerMove={(e) => {
                        if (drag?.id === b.id) setDrag({ id: b.id, overIndex: slotAt(e.clientY) })
                      }}
                      onPointerUp={finishDrag}
                      onPointerCancel={() => setDrag(null)}
                    >
                      <GripVerticalIcon className="size-3.5" />
                    </span>
                    {renaming ? (
                      <Input
                        autoFocus
                        aria-label="Favourite name"
                        value={draft}
                        onChange={(e) => setDraft(e.target.value)}
                        onBlur={() => commitRename(b)}
                        onKeyDown={(e) => {
                          e.stopPropagation()
                          if (e.key === 'Enter') commitRename(b)
                          else if (e.key === 'Escape') {
                            renamingRef.current = null
                            setRenamingId(null)
                          }
                        }}
                        className="h-6"
                      />
                    ) : (
                      <button
                        type="button"
                        onClick={() => open(b, false)}
                        onAuxClick={(e) => {
                          if (e.button === 1) {
                            e.preventDefault()
                            open(b, true)
                          }
                        }}
                        aria-disabled={unavailable || undefined}
                        title={
                          unavailable
                            ? `Remote "${b.location.remote}" is not available`
                            : displayPath(b.location)
                        }
                        className={cn(
                          'flex min-w-0 flex-1 items-center gap-2 rounded-md px-1 py-1 text-left text-[13px] outline-none focus-visible:ring-2 focus-visible:ring-ring/60',
                          unavailable && 'text-muted-foreground',
                        )}
                      >
                        {unavailable ? (
                          <TriangleAlertIcon aria-hidden className="size-4 shrink-0 text-warning" />
                        ) : b.location.path ? (
                          <FolderIcon aria-hidden className="size-4 shrink-0 text-muted-foreground" />
                        ) : (
                          <RemoteIcon
                            backendType={remoteByName.get(b.location.remote)?.backendType ?? null}
                          />
                        )}
                        <span className="min-w-0 flex-1 truncate">{b.name}</span>
                        {unavailable && <span className="text-[11px]">Unavailable</span>}
                      </button>
                    )}
                  </div>
                </ContextMenuTrigger>
                <ContextMenuContent>
                  <ContextMenuItem disabled={unavailable} onSelect={() => open(b, false)}>
                    Open
                  </ContextMenuItem>
                  <ContextMenuItem disabled={unavailable} onSelect={() => open(b, true)}>
                    Open in New Tab
                  </ContextMenuItem>
                  <ContextMenuSeparator />
                  <ContextMenuItem onSelect={() => startRename(b)}>Rename</ContextMenuItem>
                  <ContextMenuItem disabled={index === 0} onSelect={() => move(index, -1)}>
                    Move Up
                  </ContextMenuItem>
                  <ContextMenuItem disabled={index === bookmarks.length - 1} onSelect={() => move(index, 1)}>
                    Move Down
                  </ContextMenuItem>
                  <ContextMenuSeparator />
                  <ContextMenuItem destructive onSelect={() => remove.mutate(b.id)}>
                    Remove from Favourites
                  </ContextMenuItem>
                </ContextMenuContent>
              </ContextMenu>
            </li>
          )
        })}
      </ul>
    </section>
  )
}
