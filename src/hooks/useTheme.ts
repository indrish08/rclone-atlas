import { useEffect } from 'react'

import type { ThemePreference } from '@/types/ipc'

/** Apply `.dark` on <html> for light/dark/system and follow OS changes in system mode. */
export function useApplyTheme(theme: ThemePreference | undefined) {
  useEffect(() => {
    const mode = theme ?? 'system'
    const root = document.documentElement
    const mq = window.matchMedia('(prefers-color-scheme: dark)')
    const apply = () => {
      const dark = mode === 'dark' || (mode === 'system' && mq.matches)
      root.classList.toggle('dark', dark)
      root.style.colorScheme = dark ? 'dark' : 'light'
    }
    apply()
    if (mode !== 'system') return
    mq.addEventListener('change', apply)
    return () => mq.removeEventListener('change', apply)
  }, [theme])
}

/** Mirror the "Reduce transparency" appearance preference onto <html>. */
export function useApplyReduceTransparency(reduce: boolean) {
  useEffect(() => {
    document.documentElement.dataset.reduceTransparency = String(reduce)
  }, [reduce])
}
