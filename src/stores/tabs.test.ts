import { beforeEach, describe, expect, it } from 'vitest'

import type { RemotePath } from '@/types/ipc'

import { canGoBack, canGoForward, canGoUp, toSessionState, useTabsStore } from './tabs'

const loc = (path: string, remote = 'gd'): RemotePath => ({ remote, path })
const active = () => {
  const s = useTabsStore.getState()
  return s.tabs.find((t) => t.id === s.activeTabId)!
}

beforeEach(() => {
  useTabsStore.setState({
    tabs: [{ id: 't0', location: null, history: [], historyIndex: -1 }],
    activeTabId: 't0',
  })
})

describe('tab history', () => {
  it('navigates back, forward and up with independent history', () => {
    const s = useTabsStore.getState()
    s.openLocation(loc('a'))
    s.openLocation(loc('a/b'))
    s.openLocation(loc('a/b/c'))
    expect(active().location).toEqual(loc('a/b/c'))

    useTabsStore.getState().back()
    expect(active().location).toEqual(loc('a/b'))
    useTabsStore.getState().back()
    expect(active().location).toEqual(loc('a'))
    expect(canGoBack(active())).toBe(false)
    useTabsStore.getState().back() // clamped
    expect(active().location).toEqual(loc('a'))
    expect(canGoForward(active())).toBe(true)

    useTabsStore.getState().forward()
    expect(active().location).toEqual(loc('a/b'))
    useTabsStore.getState().up()
    expect(active().location).toEqual(loc('a'))
    // up pushes history, discarding the forward branch
    expect(canGoForward(active())).toBe(false)
    useTabsStore.getState().back()
    expect(active().location).toEqual(loc('a/b'))
  })

  it('does not push duplicate entries and cannot go up from the root', () => {
    const s = useTabsStore.getState()
    s.openLocation(loc(''))
    s.openLocation(loc(''))
    expect(active().history).toHaveLength(1)
    expect(canGoUp(active())).toBe(false)
    useTabsStore.getState().up()
    expect(active().history).toHaveLength(1)
  })

  it('keeps history per tab', () => {
    const s = useTabsStore.getState()
    s.openLocation(loc('x'))
    s.newTab(loc('y'))
    useTabsStore.getState().openLocation(loc('y/z'))
    useTabsStore.getState().back()
    expect(active().location).toEqual(loc('y'))
    useTabsStore.getState().setActiveTab('t0')
    expect(active().location).toEqual(loc('x'))
  })
})

describe('tab management', () => {
  it('opens in a new tab, closes, and picks a neighbour', () => {
    const s = useTabsStore.getState()
    s.openLocation(loc('a'), { newTab: true })
    s.openLocation(loc('b'), { newTab: true })
    const [t0, t1, t2] = useTabsStore.getState().tabs.map((t) => t.id)
    expect(useTabsStore.getState().activeTabId).toBe(t2)
    useTabsStore.getState().closeTab(t2!)
    expect(useTabsStore.getState().activeTabId).toBe(t1)
    useTabsStore.getState().closeTab(t0!)
    expect(useTabsStore.getState().tabs).toHaveLength(1)
    useTabsStore.getState().closeTab(t1!) // last tab stays
    expect(useTabsStore.getState().tabs).toHaveLength(1)
  })

  it('duplicates with history and cycles with wrap-around', () => {
    useTabsStore.getState().openLocation(loc('a'))
    useTabsStore.getState().openLocation(loc('a/b'))
    useTabsStore.getState().duplicateTab('t0')
    const { tabs, activeTabId } = useTabsStore.getState()
    expect(tabs).toHaveLength(2)
    expect(activeTabId).toBe(tabs[1]!.id)
    expect(tabs[1]!.history).toEqual(tabs[0]!.history)
    expect(tabs[1]!.history).not.toBe(tabs[0]!.history)

    useTabsStore.getState().cycleTab(1)
    expect(useTabsStore.getState().activeTabId).toBe('t0')
    useTabsStore.getState().cycleTab(-1)
    expect(useTabsStore.getState().activeTabId).toBe(tabs[1]!.id)
  })

  it('restores and serialises a session, skipping empty tabs', () => {
    useTabsStore.getState().restoreSession({
      tabs: [
        { id: 'a', location: loc('one') },
        { id: 'b', location: loc('two') },
      ],
      activeTabId: 'b',
    })
    expect(useTabsStore.getState().activeTabId).toBe('b')
    expect(active().history).toEqual([loc('two')])
    useTabsStore.getState().newTab()
    expect(toSessionState(useTabsStore.getState())).toEqual({
      tabs: [
        { id: 'a', location: loc('one') },
        { id: 'b', location: loc('two') },
      ],
      activeTabId: null,
    })
  })
})
