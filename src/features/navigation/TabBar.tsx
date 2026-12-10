import { Plus, X } from 'lucide-react'

import { Button } from '@/components/ui/button'
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuTrigger,
} from '@/components/ui/context-menu'
import { useSessionPersistence } from '@/hooks/useSession'
import { displayPath } from '@/lib/paths'
import { cn } from '@/lib/utils'
import { useTabsStore } from '@/stores/tabs'

import { tabTitle } from './tabTitle'

export function TabBar() {
  useSessionPersistence()
  const tabs = useTabsStore((s) => s.tabs)
  const activeTabId = useTabsStore((s) => s.activeTabId)
  const { setActiveTab, closeTab, newTab, duplicateTab } = useTabsStore.getState()
  const single = tabs.length === 1

  return (
    <div className="flex items-center gap-0.5 overflow-x-auto" role="tablist" aria-label="Tabs">
      {tabs.map((t) => {
        const active = t.id === activeTabId
        return (
          <ContextMenu key={t.id}>
            <ContextMenuTrigger asChild>
              <div
                role="tab"
                aria-selected={active}
                tabIndex={active ? 0 : -1}
                title={t.location ? displayPath(t.location) : 'New Tab'}
                className={cn(
                  'group flex h-7 max-w-48 min-w-24 cursor-default items-center gap-1 rounded-md pr-1 pl-2.5 text-[13px] outline-none select-none focus-visible:ring-2 focus-visible:ring-ring/60',
                  active ? 'bg-muted text-foreground' : 'text-muted-foreground hover:bg-muted/60',
                )}
                onClick={() => setActiveTab(t.id)}
                onAuxClick={(e) => {
                  if (e.button === 1) {
                    e.preventDefault()
                    closeTab(t.id)
                  }
                }}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' || e.key === ' ') setActiveTab(t.id)
                }}
              >
                <span className="min-w-0 flex-1 truncate">{tabTitle(t)}</span>
                {!single && (
                  <button
                    type="button"
                    aria-label={`Close tab ${tabTitle(t)}`}
                    className="rounded p-0.5 opacity-0 group-hover:opacity-100 hover:bg-border focus-visible:opacity-100"
                    onClick={(e) => {
                      e.stopPropagation()
                      closeTab(t.id)
                    }}
                  >
                    <X className="size-3" />
                  </button>
                )}
              </div>
            </ContextMenuTrigger>
            <ContextMenuContent>
              <ContextMenuItem onSelect={() => duplicateTab(t.id)}>Duplicate Tab</ContextMenuItem>
              <ContextMenuItem disabled={single} onSelect={() => closeTab(t.id)}>
                Close Tab
              </ContextMenuItem>
            </ContextMenuContent>
          </ContextMenu>
        )
      })}
      <Button
        variant="ghost"
        size="icon"
        aria-label="New tab"
        title="New tab (Ctrl+T)"
        onClick={() => newTab()}
      >
        <Plus />
      </Button>
    </div>
  )
}
