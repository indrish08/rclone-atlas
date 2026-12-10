import { SearchIcon, XIcon } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'

import { Input } from '@/components/ui/input'
import { useSearchStore } from '@/features/search/searchStore'
import { useUiStore } from '@/stores/ui'

export const SEARCH_DEBOUNCE_MS = 150

/**
 * Toolbar search field. Typing searches the local cache only (debounced);
 * remote (live) search is a separate explicit action in the panel.
 */
export function SearchBox() {
  const [value, setValue] = useState(() => useSearchStore.getState().text)
  const inputRef = useRef<HTMLInputElement>(null)
  const setText = useSearchStore((s) => s.setText)
  const setSearchOpen = useUiStore((s) => s.setSearchOpen)

  useEffect(() => {
    const timer = setTimeout(() => setText(value), SEARCH_DEBOUNCE_MS)
    return () => clearTimeout(timer)
  }, [value, setText])

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'f') {
        e.preventDefault()
        inputRef.current?.focus()
        inputRef.current?.select()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  const clear = () => {
    setValue('')
    setText('')
    setSearchOpen(false)
  }

  return (
    <div className="relative w-56">
      <SearchIcon
        aria-hidden
        className="pointer-events-none absolute top-1.5 left-2 size-4 text-muted-foreground"
      />
      <Input
        ref={inputRef}
        role="searchbox"
        aria-label="Search cached files"
        placeholder="Search cached files"
        value={value}
        onChange={(e) => {
          setValue(e.target.value)
          if (e.target.value.trim()) setSearchOpen(true)
        }}
        onFocus={() => {
          if (value.trim()) setSearchOpen(true)
        }}
        onKeyDown={(e) => {
          if (e.key === 'Escape') clear()
        }}
        className="pr-7 pl-7"
      />
      {value && (
        <button
          type="button"
          aria-label="Clear search"
          onClick={clear}
          className="absolute top-1.5 right-2 rounded-sm text-muted-foreground hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/60 outline-none"
        >
          <XIcon className="size-4" />
        </button>
      )}
    </div>
  )
}
