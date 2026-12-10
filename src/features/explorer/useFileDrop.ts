import { getCurrentWebview } from '@tauri-apps/api/webview'
import { useEffect, useRef, useState } from 'react'

/** OS file drag-and-drop onto the window (Tauri 2). `dragging` drives the drop highlight. */
export function useFileDrop(enabled: boolean, onDrop: (paths: string[]) => void): boolean {
  const [dragging, setDragging] = useState(false)
  const cb = useRef(onDrop)
  useEffect(() => {
    cb.current = onDrop
  })

  useEffect(() => {
    if (!enabled) return
    let cancelled = false
    let unlisten: (() => void) | undefined
    try {
      getCurrentWebview()
        .onDragDropEvent((event) => {
          const p = event.payload
          if (p.type === 'enter' || p.type === 'over') setDragging(true)
          else if (p.type === 'leave') setDragging(false)
          else if (p.type === 'drop') {
            setDragging(false)
            if (p.paths.length > 0) cb.current(p.paths)
          }
        })
        .then((u) => (cancelled ? u() : (unlisten = u)))
        .catch(() => {})
    } catch {
      // Not running inside Tauri (plain browser): no OS drag-and-drop.
    }
    return () => {
      cancelled = true
      unlisten?.()
      setDragging(false)
    }
  }, [enabled])

  return dragging
}
