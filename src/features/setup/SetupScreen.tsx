import { CheckIcon, CopyIcon, KeyRoundIcon, TriangleAlertIcon } from 'lucide-react'
import { useState } from 'react'

import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Progress } from '@/components/ui/progress'
import { useSetupStatus } from '@/hooks/useSetupStatus'
import { toErrorDto } from '@/lib/ipc'
import type { ErrorDto, SetupStatus } from '@/types/ipc'

import { pickConfigFile, pickRcloneExecutable } from './pickers'

export const RCLONE_INSTALL_URL = 'https://rclone.org/install/'

export interface SetupScreenProps {
  status: SetupStatus | undefined
  loading?: boolean
  queryError?: ErrorDto | null
}

function Frame({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <div className="flex h-full items-center justify-center bg-background p-6">
      <div className="glass-surface flex w-full max-w-md flex-col gap-4 rounded-lg border p-5 shadow-lg">
        <h1 className="text-[15px] font-semibold">{title}</h1>
        {children}
      </div>
    </div>
  )
}

function Checking({ text }: { text: string }) {
  return (
    <Frame title="Rclone Atlas">
      <div className="flex flex-col gap-2" role="status" aria-live="polite">
        <p className="text-xs text-muted-foreground">{text}</p>
        <Progress value={null} aria-label={text} />
      </div>
    </Frame>
  )
}

function assertNever(value: never): never {
  throw new Error(`unhandled setup phase: ${String(value)}`)
}

function Problem({ error }: { error: ErrorDto }) {
  return (
    <p
      role="alert"
      className="flex gap-2 rounded-md bg-destructive/10 p-2 text-xs text-destructive select-text"
    >
      <TriangleAlertIcon className="mt-px size-3.5 shrink-0" aria-hidden />
      <span className="break-words">{error.message}</span>
    </p>
  )
}

function CopyableUrl({ url }: { url: string }) {
  const [copied, setCopied] = useState(false)
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(url)
      setCopied(true)
      setTimeout(() => setCopied(false), 1500)
    } catch {
      /* clipboard unavailable: the URL is selectable text */
    }
  }
  return (
    <div className="flex items-center gap-2">
      <code
        className="min-w-0 flex-1 truncate rounded-md bg-muted px-2 py-1 text-xs select-text"
        data-testid="install-url"
      >
        {url}
      </code>
      <Button variant="outline" size="sm" onClick={copy} aria-label="Copy install URL">
        {copied ? <CheckIcon /> : <CopyIcon />} {copied ? 'Copied' : 'Copy'}
      </Button>
    </div>
  )
}

function PasswordForm({
  onSubmit,
  error,
}: {
  onSubmit: (pw: string) => Promise<void>
  error: ErrorDto | null
}) {
  const [password, setPassword] = useState('')
  const [busy, setBusy] = useState(false)
  return (
    <form
      className="flex flex-col gap-3"
      onSubmit={async (e) => {
        e.preventDefault()
        if (!password) return
        setBusy(true)
        try {
          await onSubmit(password)
        } finally {
          // Never keep the password around in client state.
          setPassword('')
          setBusy(false)
        }
      }}
    >
      <p className="text-xs text-muted-foreground">
        Your rclone configuration is encrypted. Enter its password to continue. It is kept in memory only and
        never saved.
      </p>
      <div className="flex flex-col gap-1.5">
        <Label htmlFor="config-password">Configuration password</Label>
        <Input
          id="config-password"
          type="password"
          autoFocus
          autoComplete="off"
          value={password}
          onChange={(e) => setPassword(e.target.value)}
        />
      </div>
      {error && <Problem error={error} />}
      <div className="flex justify-end">
        <Button type="submit" disabled={busy || !password}>
          <KeyRoundIcon /> Unlock
        </Button>
      </div>
    </form>
  )
}

export function SetupScreen({ status, loading, queryError }: SetupScreenProps) {
  const setup = useSetupStatus()
  const [actionError, setActionError] = useState<ErrorDto | null>(null)
  const [busy, setBusy] = useState(false)

  const run = async (fn: () => Promise<unknown>) => {
    setActionError(null)
    setBusy(true)
    try {
      await fn()
    } catch (e) {
      setActionError(toErrorDto(e))
    } finally {
      setBusy(false)
    }
  }
  const choose = (picker: () => Promise<string | null>, apply: (p: string) => Promise<unknown>) =>
    run(async () => {
      const p = await picker()
      if (p) await apply(p)
    })

  const retry = () => run(() => setup.retry())

  if (queryError && !status) {
    return (
      <Frame title="Can't reach the app backend">
        <Problem error={queryError} />
        <div className="flex justify-end">
          <Button onClick={retry}>Retry</Button>
        </div>
      </Frame>
    )
  }

  if (loading || !status) return <Checking text="Looking for rclone…" />
  switch (status.phase) {
    case 'detecting':
    case 'ready':
      return <Checking text="Looking for rclone…" />
    case 'starting':
      return <Checking text="Starting rclone…" />
    case 'rcloneMissing':
    case 'needsConfigPassword':
    case 'failed':
    case 'stopped':
      break
    default:
      return assertNever(status.phase)
  }

  const error = actionError ?? (status.phase === 'failed' ? status.error : null)

  if (status.phase === 'rcloneMissing') {
    return (
      <Frame title="rclone was not found">
        <p className="text-xs text-muted-foreground">
          Rclone Atlas uses rclone to talk to your cloud storage. Install it, or point the app at an existing
          executable.
        </p>
        <div className="flex flex-col gap-1.5">
          <span className="text-xs text-muted-foreground">Install instructions</span>
          <CopyableUrl url={RCLONE_INSTALL_URL} />
        </div>
        {error && <Problem error={error} />}
        <div className="flex justify-end gap-2">
          <Button
            variant="outline"
            disabled={busy}
            onClick={() => choose(pickRcloneExecutable, (p) => setup.setRclonePath(p))}
          >
            Choose rclone executable…
          </Button>
          <Button disabled={busy} onClick={retry}>
            Retry
          </Button>
        </div>
      </Frame>
    )
  }

  if (status.phase === 'needsConfigPassword') {
    return (
      <Frame title="Unlock rclone configuration">
        <PasswordForm
          error={error}
          onSubmit={async (pw) => {
            setActionError(null)
            try {
              await setup.unlockConfig(pw)
            } catch (e) {
              setActionError(toErrorDto(e))
            }
          }}
        />
      </Frame>
    )
  }

  if (status.phase === 'stopped') {
    return (
      <Frame title="rclone is stopped">
        <p className="text-xs text-muted-foreground">rclone was shut down. Start it again to continue.</p>
        <div className="flex justify-end gap-2">
          <Button disabled={busy} onClick={retry}>
            Start rclone
          </Button>
        </div>
      </Frame>
    )
  }

  // failed
  return (
    <Frame title="rclone could not be started">
      {error ? (
        <Problem error={error} />
      ) : (
        <p className="text-xs text-muted-foreground">An unknown problem stopped rclone from starting.</p>
      )}
      <div className="flex justify-end gap-2">
        <Button
          variant="outline"
          disabled={busy}
          onClick={() => choose(pickConfigFile, (p) => setup.setRcloneConfigPath(p))}
        >
          Choose config file…
        </Button>
        <Button disabled={busy} onClick={retry}>
          Retry
        </Button>
      </div>
    </Frame>
  )
}
