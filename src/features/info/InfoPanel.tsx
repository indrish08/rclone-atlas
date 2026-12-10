import { summarize } from '@/features/info/summary'
import { formatBytes } from '@/lib/bytes'
import { formatDateTime } from '@/features/search/format'
import { displayPath } from '@/lib/paths'
import { useSelectedEntries } from '@/stores/selection'
import { useActiveLocation } from '@/stores/tabs'
import type { FileEntry } from '@/types/ipc'

function Field({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex flex-col gap-0.5">
      <dt className="text-[11px] text-muted-foreground">{label}</dt>
      {/* Plain text node only: names and IDs come from the remote. */}
      <dd className="text-[13px] break-all select-text">{value}</dd>
    </div>
  )
}

export function InfoPanel() {
  const selected = useSelectedEntries()
  const location = useActiveLocation()

  return (
    <aside aria-label="Details" className="flex h-full min-h-0 w-full flex-col gap-3 overflow-auto p-3">
      <h2 className="text-sm font-semibold">Details</h2>
      {selected.length === 0 && (
        <p className="text-xs text-muted-foreground">
          {location ? `Nothing selected in ${displayPath(location)}` : 'Nothing selected'}
        </p>
      )}
      {selected.length === 1 && <SingleInfo entry={selected[0]!} remote={location?.remote ?? null} />}
      {selected.length > 1 && <MultiInfo entries={selected} />}
    </aside>
  )
}

function SingleInfo({ entry, remote }: { entry: FileEntry; remote: string | null }) {
  return (
    <dl className="flex flex-col gap-2">
      <Field label="Name" value={entry.name} />
      <Field label="Kind" value={entry.isDir ? 'Folder' : 'File'} />
      <Field label="Size" value={entry.size === null ? 'Unknown' : formatBytes(entry.size)} />
      <Field label="Modified" value={entry.modTime === null ? 'Unknown' : formatDateTime(entry.modTime)} />
      {entry.mimeType && <Field label="Type (MIME)" value={entry.mimeType} />}
      <Field
        label="Location"
        value={remote === null ? entry.path : displayPath({ remote, path: entry.path })}
      />
      {entry.providerId && <Field label="Provider ID" value={entry.providerId} />}
    </dl>
  )
}

function MultiInfo({ entries }: { entries: readonly FileEntry[] }) {
  const s = summarize(entries)
  const parts = [
    `${s.files} file${s.files === 1 ? '' : 's'}`,
    `${s.folders} folder${s.folders === 1 ? '' : 's'}`,
  ]
  return (
    <dl className="flex flex-col gap-2">
      <Field label="Selection" value={`${entries.length} items (${parts.join(', ')})`} />
      <Field
        label="Total known size"
        value={
          formatBytes(s.total.toString()) + (s.unknown > 0 ? ` (${s.unknown} without a known size)` : '')
        }
      />
    </dl>
  )
}
