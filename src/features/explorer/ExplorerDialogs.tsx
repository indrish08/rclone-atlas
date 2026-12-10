import { useQuery } from '@tanstack/react-query'
import { useState, type FormEvent } from 'react'

import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { api, toErrorDto } from '@/lib/ipc'
import { displayPath } from '@/lib/paths'
import type {
  ConflictInfo,
  ConflictPolicy,
  Endpoint,
  FileEntry,
  RemotePath,
  TransferRequest,
} from '@/types/ipc'

import { deleteWarning, nameProblem } from './names'
import type { ExplorerDialog } from './useExplorerActions'

const MAX_LISTED = 5

function endpointLabel(e: Endpoint): string {
  return e.type === 'local' ? e.path : displayPath(e.location)
}

function DeleteDialog({
  location,
  entries,
  onClose,
  onDeleted,
}: {
  location: RemotePath
  entries: FileEntry[]
  onClose: () => void
  onDeleted: () => void
}) {
  const [busy, setBusy] = useState(false)
  const [failures, setFailures] = useState<string[] | null>(null)
  const caps = useQuery({
    queryKey: ['capabilities', location.remote],
    queryFn: () => api.getRemoteCapabilities(location.remote),
    retry: false,
    staleTime: 5 * 60_000,
  })

  const confirm = async () => {
    setBusy(true)
    try {
      const report = await api.deleteEntries(
        entries.map((e) => ({ remote: location.remote, path: e.path })),
        true,
      )
      onDeleted()
      if (report.failed.length === 0) {
        onClose()
      } else {
        setFailures(report.failed.map((f) => `${displayPath(f.location)}: ${f.error.message}`))
      }
    } catch (e) {
      setFailures([toErrorDto(e).message])
    } finally {
      setBusy(false)
    }
  }

  const title = entries.length === 1 ? `Delete “${entries[0]!.name}”?` : `Delete ${entries.length} items?`
  return (
    <AlertDialog open onOpenChange={(o) => !o && !busy && onClose()}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{failures ? 'Delete finished with errors' : title}</AlertDialogTitle>
          <AlertDialogDescription>
            {failures ? 'Some items could not be deleted.' : deleteWarning(caps.data?.usesTrash)}
          </AlertDialogDescription>
        </AlertDialogHeader>
        {failures ? (
          <ul role="alert" className="max-h-40 overflow-auto text-xs text-destructive">
            {failures.map((f) => (
              <li key={f}>{f}</li>
            ))}
          </ul>
        ) : (
          entries.length > 1 && (
            <ul className="max-h-40 overflow-auto text-xs">
              {entries.slice(0, MAX_LISTED).map((e) => (
                <li key={e.path} className="truncate">
                  {e.name}
                </li>
              ))}
              {entries.length > MAX_LISTED && (
                <li className="text-muted-foreground">and {entries.length - MAX_LISTED} more</li>
              )}
            </ul>
          )
        )}
        <AlertDialogFooter>
          <AlertDialogCancel disabled={busy}>{failures ? 'Close' : 'Cancel'}</AlertDialogCancel>
          {!failures && (
            <AlertDialogAction
              destructive
              disabled={busy}
              onClick={(e) => {
                e.preventDefault()
                void confirm()
              }}
            >
              Delete
            </AlertDialogAction>
          )}
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}

function NameDialog({
  title,
  description,
  initial,
  submitLabel,
  onSubmit,
  onClose,
}: {
  title: string
  description?: string
  initial: string
  submitLabel: string
  onSubmit: (name: string) => Promise<void>
  onClose: () => void
}) {
  const [name, setName] = useState(initial)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  const submit = async (e: FormEvent) => {
    e.preventDefault()
    const problem = nameProblem(name)
    if (problem) return setError(problem)
    setBusy(true)
    try {
      await onSubmit(name.trim())
      onClose()
    } catch (err) {
      setError(toErrorDto(err).message)
      setBusy(false)
    }
  }

  return (
    <Dialog open onOpenChange={(o) => !o && !busy && onClose()}>
      <DialogContent>
        <form onSubmit={submit} className="grid gap-3">
          <DialogHeader>
            <DialogTitle>{title}</DialogTitle>
            <DialogDescription>{description ?? 'Names cannot contain “/”.'}</DialogDescription>
          </DialogHeader>
          <Input
            autoFocus
            aria-label="Name"
            value={name}
            onFocus={(e) => {
              // Select the base name only, like Finder/Explorer.
              const dot = e.target.value.lastIndexOf('.')
              e.target.setSelectionRange(0, dot > 0 ? dot : e.target.value.length)
            }}
            onChange={(e) => {
              setName(e.target.value)
              setError(null)
            }}
          />
          {error && (
            <p role="alert" className="text-xs text-destructive">
              {error}
            </p>
          )}
          <DialogFooter>
            <Button variant="outline" onClick={onClose} disabled={busy}>
              Cancel
            </Button>
            <Button type="submit" disabled={busy}>
              {submitLabel}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

function ConflictDialog({
  conflicts,
  onChoose,
  onCancel,
}: {
  conflicts: ConflictInfo[]
  onChoose: (policy: ConflictPolicy) => void
  onCancel: () => void
}) {
  return (
    <Dialog open onOpenChange={(o) => !o && onCancel()}>
      <DialogContent showClose={false}>
        <DialogHeader>
          <DialogTitle>
            {conflicts.length === 1
              ? 'An item with this name already exists'
              : `${conflicts.length} items already exist`}
          </DialogTitle>
          <DialogDescription>Your choice applies to all conflicting items.</DialogDescription>
        </DialogHeader>
        <ul className="max-h-40 overflow-auto text-xs">
          {conflicts.slice(0, MAX_LISTED).map((c) => (
            <li key={endpointLabel(c.destination)} className="truncate">
              {endpointLabel(c.destination)}
            </li>
          ))}
          {conflicts.length > MAX_LISTED && (
            <li className="text-muted-foreground">and {conflicts.length - MAX_LISTED} more</li>
          )}
        </ul>
        <DialogFooter>
          <Button variant="outline" onClick={onCancel}>
            Cancel
          </Button>
          <Button variant="secondary" onClick={() => onChoose('skip')}>
            Skip
          </Button>
          <Button variant="secondary" onClick={() => onChoose('keepBoth')}>
            Keep Both
          </Button>
          <Button variant="destructive" onClick={() => onChoose('replace')}>
            Replace
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

export interface ExplorerDialogsProps {
  location: RemotePath
  dialog: ExplorerDialog | null
  onClose: () => void
  onChanged: () => void
  onResolveConflicts: (request: TransferRequest, policy: ConflictPolicy) => void
  onConfirmOpen: (entry: FileEntry) => void
}

export function ExplorerDialogs({
  location,
  dialog,
  onClose,
  onChanged,
  onResolveConflicts,
  onConfirmOpen,
}: ExplorerDialogsProps) {
  if (!dialog) return null
  switch (dialog.type) {
    case 'delete':
      return (
        <DeleteDialog location={location} entries={dialog.entries} onClose={onClose} onDeleted={onChanged} />
      )
    case 'rename':
      return (
        <NameDialog
          title={`Rename “${dialog.entry.name}”`}
          initial={dialog.entry.name}
          submitLabel="Rename"
          onClose={onClose}
          onSubmit={async (name) => {
            if (name !== dialog.entry.name) {
              await api.renameEntry({ remote: location.remote, path: dialog.entry.path }, name)
              onChanged()
            }
          }}
        />
      )
    case 'newFolder':
      return (
        <NameDialog
          title="New Folder"
          initial="untitled folder"
          submitLabel="Create"
          onClose={onClose}
          onSubmit={async (name) => {
            await api.createDirectory(location, name)
            onChanged()
          }}
        />
      )
    case 'conflict':
      return (
        <ConflictDialog
          conflicts={dialog.conflicts}
          onCancel={onClose}
          onChoose={(policy) => onResolveConflicts(dialog.request, policy)}
        />
      )
    case 'dangerous':
      return (
        <AlertDialog open onOpenChange={(o) => !o && onClose()}>
          <AlertDialogContent>
            <AlertDialogHeader>
              <AlertDialogTitle>Open “{dialog.entry.name}”?</AlertDialogTitle>
              <AlertDialogDescription>{dialog.reason}</AlertDialogDescription>
            </AlertDialogHeader>
            <AlertDialogFooter>
              <AlertDialogCancel>Cancel</AlertDialogCancel>
              <AlertDialogAction destructive onClick={() => onConfirmOpen(dialog.entry)}>
                Open Anyway
              </AlertDialogAction>
            </AlertDialogFooter>
          </AlertDialogContent>
        </AlertDialog>
      )
  }
}
