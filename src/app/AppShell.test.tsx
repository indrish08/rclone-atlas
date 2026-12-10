import { screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import { mockIpcModule } from '@/test/mockIpc'
import { renderWithProviders } from '@/test/render'
import { useUiStore } from '@/stores/ui'

vi.mock('@/lib/ipc', async (orig) =>
  mockIpcModule(await orig(), { getPreferences: async () => ({}) as never }),
)

const slot = vi.hoisted(() => (name: string) => () => <div data-testid={name} />)
vi.mock('@/features/explorer/ExplorerView', () => ({ ExplorerView: slot('explorer') }))
vi.mock('@/features/navigation/TabBar', () => ({ TabBar: slot('tabbar') }))
vi.mock('@/features/navigation/NavigationControls', () => ({ NavigationControls: slot('navcontrols') }))
vi.mock('@/features/navigation/Breadcrumbs', () => ({ Breadcrumbs: slot('breadcrumbs') }))
vi.mock('@/features/navigation/DirectoryStatusBar', () => ({ DirectoryStatusBar: slot('statusbar') }))
vi.mock('@/features/remotes/RemotesSection', () => ({ RemotesSection: slot('remotes') }))
vi.mock('@/features/bookmarks/BookmarksSection', () => ({ BookmarksSection: slot('bookmarks') }))
vi.mock('@/features/search/SearchBox', () => ({ SearchBox: slot('searchbox') }))
vi.mock('@/features/search/SearchPanel', () => ({ SearchPanel: slot('searchpanel') }))
vi.mock('@/features/transfers/TransfersButton', () => ({ TransfersButton: slot('transfersbutton') }))
vi.mock('@/features/transfers/TransferPanel', () => ({ TransferPanel: slot('transferpanel') }))
vi.mock('@/features/info/InfoPanel', () => ({ InfoPanel: slot('infopanel') }))
vi.mock('@/features/cache/CacheSettings', () => ({ CacheSettings: slot('cachesettings') }))

import { AppShell } from './AppShell'

beforeEach(() => {
  useUiStore.setState({
    searchOpen: false,
    infoPanelOpen: false,
    transfersOpen: false,
    sidebarCollapsed: false,
    settingsOpen: false,
  })
})

describe('AppShell', () => {
  it('renders the fixed slots in their regions', () => {
    renderWithProviders(<AppShell />)
    for (const id of [
      'remotes',
      'bookmarks',
      'tabbar',
      'navcontrols',
      'breadcrumbs',
      'searchbox',
      'transfersbutton',
      'explorer',
      'statusbar',
    ]) {
      expect(screen.getByTestId(id)).toBeInTheDocument()
    }
    expect(screen.getByRole('toolbar')).toContainElement(screen.getByTestId('breadcrumbs'))
    expect(screen.getByTestId('sidebar')).toContainElement(screen.getByTestId('remotes'))
    expect(screen.queryByTestId('searchpanel')).not.toBeInTheDocument()
    expect(screen.queryByTestId('infopanel')).not.toBeInTheDocument()
    expect(screen.queryByTestId('transferpanel')).not.toBeInTheDocument()
  })

  it('swaps explorer for search panel and shows optional panels from store state', () => {
    useUiStore.setState({ searchOpen: true, infoPanelOpen: true, transfersOpen: true })
    renderWithProviders(<AppShell />)
    expect(screen.getByTestId('searchpanel')).toBeInTheDocument()
    expect(screen.queryByTestId('explorer')).not.toBeInTheDocument()
    expect(screen.getByTestId('infopanel')).toBeInTheDocument()
    expect(screen.getByTestId('transferpanel')).toBeInTheDocument()
  })

  it('hides the sidebar when collapsed', () => {
    useUiStore.setState({ sidebarCollapsed: true })
    renderWithProviders(<AppShell />)
    expect(screen.queryByTestId('sidebar')).not.toBeInTheDocument()
    useUiStore.setState({ sidebarCollapsed: false })
  })
})
