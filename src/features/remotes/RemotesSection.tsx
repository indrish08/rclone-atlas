import { useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'

import { Tooltip } from '@/components/ui/tooltip'
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuTrigger,
} from '@/components/ui/context-menu'
import { BOOKMARKS_KEY } from '@/features/bookmarks/useBookmarks'
import { RemoteIcon } from '@/features/remotes/RemoteIcon'
import { remoteStatusDescription, STATUS_DOT_CLASS, STATUS_LABEL } from '@/features/remotes/remoteStatus'
import { useRemotes } from '@/hooks/useRemotes'
import { api, toErrorDto } from '@/lib/ipc'
import { rootOf, samePath } from '@/lib/paths'
import { cn } from '@/lib/utils'
import { useActiveLocation, useTabsStore } from '@/stores/tabs'
import type { Remote } from '@/types/ipc'

function StatusDot({ remote }: { remote: Remote }) {
  return (
    <Tooltip label={remoteStatusDescription(remote)} side="right">
      <span
        role="img"
        aria-label={`Status: ${STATUS_LABEL[remote.status]}`}
        data-status={remote.status}
        className={cn('size-1.5 shrink-0 rounded-full', STATUS_DOT_CLASS[remote.status])}
      />
    </Tooltip>
  )
}

export function RemotesSection() {
  const { data: remotes, isLoading, error } = useRemotes()
  const client = useQueryClient()
  const active = useActiveLocation()
  const [actionError, setActionError] = useState<string | null>(null)

  const open = (remote: string, newTab: boolean) =>
    useTabsStore.getState().openLocation(rootOf(remote), { newTab })
  const favourite = async (remote: string) => {
    setActionError(null)
    try {
      await api.addBookmark(rootOf(remote), remote)
      await client.invalidateQueries({ queryKey: BOOKMARKS_KEY })
    } catch (e) {
      setActionError(toErrorDto(e).message)
    }
  }

  return (
    <section aria-label="Remotes" className="flex flex-col gap-0.5 px-2 py-1">
      <h2 className="px-1 pb-0.5 text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
        Remotes
      </h2>
      {isLoading && <p className="px-1 text-xs text-muted-foreground">Loading remotes…</p>}
      {error && (
        <p className="px-1 text-xs text-destructive">Could not load remotes: {toErrorDto(error).message}</p>
      )}
      {actionError && <p className="px-1 text-xs text-destructive">{actionError}</p>}
      {remotes && remotes.length === 0 && (
        <p className="px-1 text-xs text-muted-foreground">
          No remotes configured. Add one with rclone config.
        </p>
      )}
      <ul className="flex flex-col gap-px">
        {remotes?.map((r) => (
          <li key={r.name}>
            <ContextMenu>
              <ContextMenuTrigger asChild>
                <button
                  type="button"
                  onClick={() => open(r.name, false)}
                  onAuxClick={(e) => {
                    if (e.button === 1) {
                      e.preventDefault()
                      open(r.name, true)
                    }
                  }}
                  aria-current={
                    active?.remote === r.name && samePath(active, rootOf(r.name)) ? 'page' : undefined
                  }
                  className={cn(
                    'flex w-full items-center gap-2 rounded-md px-1.5 py-1 text-left text-[13px] outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring/60',
                    active?.remote === r.name && 'bg-accent text-accent-foreground',
                  )}
                >
                  <RemoteIcon backendType={r.backendType} />
                  <span className="min-w-0 flex-1 truncate">{r.name}</span>
                  <StatusDot remote={r} />
                </button>
              </ContextMenuTrigger>
              <ContextMenuContent>
                <ContextMenuItem onSelect={() => open(r.name, false)}>Open</ContextMenuItem>
                <ContextMenuItem onSelect={() => open(r.name, true)}>Open in New Tab</ContextMenuItem>
                <ContextMenuItem onSelect={() => void favourite(r.name)}>Add to Favourites</ContextMenuItem>
              </ContextMenuContent>
            </ContextMenu>
          </li>
        ))}
      </ul>
    </section>
  )
}
