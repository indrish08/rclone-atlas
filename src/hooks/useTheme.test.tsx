import { act, renderHook } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { useApplyReduceTransparency, useApplyTheme } from './useTheme'

function mockMedia(initial: boolean) {
  let matches = initial
  const listeners = new Set<() => void>()
  window.matchMedia = vi.fn(
    () =>
      ({
        get matches() {
          return matches
        },
        addEventListener: (_: string, cb: () => void) => listeners.add(cb),
        removeEventListener: (_: string, cb: () => void) => listeners.delete(cb),
      }) as unknown as MediaQueryList,
  )
  return (v: boolean) => {
    matches = v
    listeners.forEach((l) => l())
  }
}

afterEach(() => {
  document.documentElement.className = ''
  delete document.documentElement.dataset.reduceTransparency
})

describe('useApplyTheme', () => {
  it('applies dark and light explicitly regardless of the OS', () => {
    mockMedia(false)
    const { rerender } = renderHook(({ t }) => useApplyTheme(t), {
      initialProps: { t: 'dark' as const } as { t: 'dark' | 'light' },
    })
    expect(document.documentElement).toHaveClass('dark')
    rerender({ t: 'light' })
    expect(document.documentElement).not.toHaveClass('dark')
  })

  it('follows the OS in system mode, including live changes', () => {
    const setOs = mockMedia(true)
    renderHook(() => useApplyTheme('system'))
    expect(document.documentElement).toHaveClass('dark')
    act(() => setOs(false))
    expect(document.documentElement).not.toHaveClass('dark')
  })

  it('ignores OS changes in explicit mode', () => {
    const setOs = mockMedia(false)
    renderHook(() => useApplyTheme('light'))
    act(() => setOs(true))
    expect(document.documentElement).not.toHaveClass('dark')
  })
})

describe('useApplyReduceTransparency', () => {
  it('mirrors the preference on <html>', () => {
    const { rerender } = renderHook(({ r }) => useApplyReduceTransparency(r), { initialProps: { r: true } })
    expect(document.documentElement.dataset.reduceTransparency).toBe('true')
    rerender({ r: false })
    expect(document.documentElement.dataset.reduceTransparency).toBe('false')
  })
})
