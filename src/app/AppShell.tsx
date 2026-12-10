import { useShellShortcuts } from '@/app/useShortcuts'
import { Sidebar } from '@/app/Sidebar'
import { Toolbar } from '@/app/Toolbar'
import { ExplorerView } from '@/features/explorer/ExplorerView'
import { InfoPanel } from '@/features/info/InfoPanel'
import { DirectoryStatusBar } from '@/features/navigation/DirectoryStatusBar'
import { TabBar } from '@/features/navigation/TabBar'
import { SearchPanel } from '@/features/search/SearchPanel'
import { SettingsView } from '@/features/settings/SettingsView'
import { TransferPanel } from '@/features/transfers/TransferPanel'
import { useUiStore } from '@/stores/ui'

export function AppShell() {
  useShellShortcuts()
  const searchOpen = useUiStore((s) => s.searchOpen)
  const infoPanelOpen = useUiStore((s) => s.infoPanelOpen)
  const transfersOpen = useUiStore((s) => s.transfersOpen)

  return (
    <div className="flex h-full w-full overflow-hidden bg-background text-foreground">
      <Sidebar />
      <div className="flex min-w-0 flex-1 flex-col">
        <TabBar />
        <Toolbar />
        <div className="flex min-h-0 flex-1">
          <main className="min-w-0 flex-1" aria-label="Files">
            {searchOpen ? <SearchPanel /> : <ExplorerView />}
          </main>
          {infoPanelOpen && (
            <aside aria-label="Details" className="w-72 shrink-0 overflow-y-auto border-l bg-background">
              <InfoPanel />
            </aside>
          )}
        </div>
        {transfersOpen && (
          <section aria-label="Transfers" className="h-72 shrink-0 border-t bg-background">
            <TransferPanel />
          </section>
        )}
        <footer className="flex h-6 shrink-0 items-center border-t px-3 text-xs text-muted-foreground">
          <DirectoryStatusBar />
        </footer>
      </div>
      <SettingsView />
    </div>
  )
}
