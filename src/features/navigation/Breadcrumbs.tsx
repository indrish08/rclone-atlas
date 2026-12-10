import { useQuery } from '@tanstack/react-query'
import { ChevronRight } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'

import { Input } from '@/components/ui/input'
import { api } from '@/lib/ipc'
import { displayPath, samePath, segments } from '@/lib/paths'
import { cn } from '@/lib/utils'
import { useActiveLocation, useTabsStore } from '@/stores/tabs'

import { useAddressBarStore } from './addressBarStore'
import { parseLocation } from './parseLocation'

function AddressField({ initial, onDone }: { initial: string; onDone: () => void }) {
  const [value, setValue] = useState(initial)
  const [error, setError] = useState<string | null>(null)
  const ref = useRef<HTMLInputElement>(null)
  const remotes = useQuery({
    queryKey: ['remotes'],
    queryFn: api.listRemotes,
    retry: false,
    staleTime: 30_000,
  })

  useEffect(() => {
    ref.current?.focus()
    ref.current?.select()
  }, [])

  const submit = () => {
    const known = remotes.data?.map((r) => r.name)
    const parsed = parseLocation(value, known)
    if (!parsed.ok) {
      setError(parsed.error)
      return
    }
    useTabsStore.getState().openLocation(parsed.location)
    onDone()
  }

  return (
    <div className="relative min-w-0 flex-1">
      <Input
        ref={ref}
        aria-label="Location"
        aria-invalid={error ? true : undefined}
        spellCheck={false}
        value={value}
        className={cn('h-7 font-mono text-xs', error && 'border-destructive')}
        onChange={(e) => {
          setValue(e.target.value)
          setError(null)
        }}
        onKeyDown={(e) => {
          if (e.key === 'Enter') {
            e.preventDefault()
            submit()
          } else if (e.key === 'Escape') {
            e.preventDefault()
            onDone()
          }
        }}
        onBlur={onDone}
      />
      {error && (
        <div
          role="alert"
          className="absolute top-full left-0 z-10 mt-1 rounded-md bg-destructive px-2 py-1 text-xs text-destructive-foreground shadow"
        >
          {error}
        </div>
      )}
    </div>
  )
}

export function Breadcrumbs() {
  const location = useActiveLocation()
  const editing = useAddressBarStore((s) => s.editing)
  const stopEditing = useAddressBarStore((s) => s.stopEditing)
  const startEditing = useAddressBarStore((s) => s.startEditing)
  const openLocation = useTabsStore((s) => s.openLocation)

  if (editing) {
    return <AddressField initial={location ? displayPath(location) : ''} onDone={stopEditing} />
  }
  if (!location) {
    return (
      <button
        type="button"
        className="min-w-0 flex-1 truncate rounded-md px-2 py-1 text-left text-[13px] text-muted-foreground hover:bg-muted"
        onClick={startEditing}
      >
        Choose a remote
      </button>
    )
  }
  const segs = segments(location)
  return (
    <nav
      aria-label="Breadcrumbs"
      className="flex min-w-0 flex-1 items-center overflow-hidden rounded-md px-1 text-[13px]"
    >
      <ol className="flex min-w-0 items-center">
        {segs.map((seg, i) => {
          const last = i === segs.length - 1
          const label = i === 0 ? `${seg.remote}:` : seg.path.slice(seg.path.lastIndexOf('/') + 1)
          return (
            <li key={seg.path} className="flex min-w-0 items-center">
              {i > 0 && <ChevronRight className="mx-0.5 size-3 shrink-0 text-muted-foreground" aria-hidden />}
              <button
                type="button"
                title={displayPath(seg)}
                aria-current={last ? 'page' : undefined}
                className={cn(
                  'truncate rounded px-1.5 py-0.5 hover:bg-muted',
                  last ? 'font-medium text-foreground' : 'text-muted-foreground',
                )}
                onClick={() => !samePath(seg, location) && openLocation(seg)}
              >
                {label}
              </button>
            </li>
          )
        })}
      </ol>
      <button
        type="button"
        aria-label="Edit location"
        className="min-w-4 flex-1 self-stretch cursor-text"
        onClick={startEditing}
      />
    </nav>
  )
}
