import { InfoIcon, PanelLeftIcon } from 'lucide-react'

import { IconButton } from '@/components/ui/icon-button'
import { Breadcrumbs } from '@/features/navigation/Breadcrumbs'
import { NavigationControls } from '@/features/navigation/NavigationControls'
import { SearchBox } from '@/features/search/SearchBox'
import { TransfersButton } from '@/features/transfers/TransfersButton'
import { useUiStore } from '@/stores/ui'

export function Toolbar() {
  const collapsed = useUiStore((s) => s.sidebarCollapsed)
  const setCollapsed = useUiStore((s) => s.setSidebarCollapsed)
  const infoOpen = useUiStore((s) => s.infoPanelOpen)
  const setInfoOpen = useUiStore((s) => s.setInfoPanelOpen)

  return (
    <header
      role="toolbar"
      aria-label="Toolbar"
      className="glass-surface flex h-11 shrink-0 items-center gap-2 border-b px-2"
    >
      <IconButton
        label={collapsed ? 'Show sidebar' : 'Hide sidebar'}
        shortcut="Ctrl+B"
        aria-pressed={!collapsed}
        icon={<PanelLeftIcon />}
        onClick={() => setCollapsed(!collapsed)}
      />
      <NavigationControls />
      <div className="min-w-0 flex-1">
        <Breadcrumbs />
      </div>
      <SearchBox />
      <TransfersButton />
      <IconButton
        label="Info panel"
        aria-pressed={infoOpen}
        icon={<InfoIcon />}
        className={infoOpen ? 'bg-hover' : undefined}
        onClick={() => setInfoOpen(!infoOpen)}
      />
    </header>
  )
}
