import { SettingsIcon } from 'lucide-react'
import { useCallback, useRef } from 'react'

import { Button } from '@/components/ui/button'
import { BookmarksSection } from '@/features/bookmarks/BookmarksSection'
import { RemotesSection } from '@/features/remotes/RemotesSection'
import { SIDEBAR_MAX, SIDEBAR_MIN, useUiStore } from '@/stores/ui'

export function Sidebar() {
  const width = useUiStore((s) => s.sidebarWidth)
  const setWidth = useUiStore((s) => s.setSidebarWidth)
  const collapsed = useUiStore((s) => s.sidebarCollapsed)
  const openSettings = useUiStore((s) => s.openSettings)
  const drag = useRef<{ x: number; w: number } | null>(null)

  const onPointerDown = useCallback(
    (e: React.PointerEvent<HTMLDivElement>) => {
      e.currentTarget.setPointerCapture(e.pointerId)
      drag.current = { x: e.clientX, w: width }
    },
    [width],
  )
  const onPointerMove = useCallback(
    (e: React.PointerEvent) => {
      if (drag.current) setWidth(drag.current.w + e.clientX - drag.current.x)
    },
    [setWidth],
  )
  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'ArrowLeft') setWidth(width - 16)
    else if (e.key === 'ArrowRight') setWidth(width + 16)
    else return
    e.preventDefault()
  }

  if (collapsed) return null
  return (
    <aside
      aria-label="Sidebar"
      className="glass-surface relative flex shrink-0 flex-col border-r"
      style={{ width }}
      data-testid="sidebar"
    >
      <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-2 pt-3 pb-2">
        <RemotesSection />
        <BookmarksSection />
      </div>
      <div className="border-t p-2">
        <Button variant="ghost" className="w-full justify-start" onClick={() => openSettings()}>
          <SettingsIcon /> Settings
        </Button>
      </div>
      <div
        role="separator"
        aria-orientation="vertical"
        aria-label="Resize sidebar"
        aria-valuemin={SIDEBAR_MIN}
        aria-valuemax={SIDEBAR_MAX}
        aria-valuenow={width}
        tabIndex={0}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={() => (drag.current = null)}
        onKeyDown={onKeyDown}
        className="absolute inset-y-0 -right-1 z-10 w-2 cursor-col-resize hover:bg-primary/30 focus-visible:bg-primary/40"
      />
    </aside>
  )
}
