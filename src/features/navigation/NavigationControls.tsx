import { ArrowLeft, ArrowRight, ArrowUp, RefreshCw } from 'lucide-react'

import { Button } from '@/components/ui/button'
import { Tooltip, TooltipProvider } from '@/components/ui/tooltip'
import { useDirectory, useRefreshDirectory } from '@/hooks/useDirectory'
import { canGoBack, canGoForward, canGoUp, useActiveTab, useTabsStore } from '@/stores/tabs'

export function NavigationControls() {
  const tab = useActiveTab()
  const { back, forward, up } = useTabsStore.getState()
  const dir = useDirectory(tab.location)
  const refresh = useRefreshDirectory()
  const refreshing = dir.data?.state === 'refreshing' || dir.isFetching

  return (
    <TooltipProvider>
      <div className="flex items-center gap-0.5" role="toolbar" aria-label="Navigation">
        <Tooltip label="Back (Alt+Left)">
          <Button variant="ghost" size="icon" aria-label="Back" disabled={!canGoBack(tab)} onClick={back}>
            <ArrowLeft />
          </Button>
        </Tooltip>
        <Tooltip label="Forward (Alt+Right)">
          <Button
            variant="ghost"
            size="icon"
            aria-label="Forward"
            disabled={!canGoForward(tab)}
            onClick={forward}
          >
            <ArrowRight />
          </Button>
        </Tooltip>
        <Tooltip label="Up (Alt+Up)">
          <Button variant="ghost" size="icon" aria-label="Up" disabled={!canGoUp(tab)} onClick={up}>
            <ArrowUp />
          </Button>
        </Tooltip>
        <Tooltip label="Refresh (F5)">
          <Button
            variant="ghost"
            size="icon"
            aria-label="Refresh"
            disabled={!tab.location}
            onClick={() => tab.location && void refresh(tab.location)}
          >
            <RefreshCw className={refreshing ? 'animate-spin' : undefined} />
          </Button>
        </Tooltip>
      </div>
    </TooltipProvider>
  )
}
