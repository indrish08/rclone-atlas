import { useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'

import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import { Spinner } from '@/components/ui/spinner'
import { StatusDot } from '@/components/ui/status-dot'
import { Switch } from '@/components/ui/switch'
import { CacheSettings } from '@/features/cache/CacheSettings'
import { pickConfigFile, pickDirectory, pickRcloneExecutable } from '@/features/setup/pickers'
import { PREFERENCES_KEY, usePreferences } from '@/hooks/usePreferences'
import { useSetupStatus } from '@/hooks/useSetupStatus'
import { toErrorDto } from '@/lib/ipc'
import { cn } from '@/lib/utils'
import { type SettingsSection, useUiStore } from '@/stores/ui'
import type { ErrorDto, Preferences, SetupPhase, ThemePreference } from '@/types/ipc'

import {
  fieldsFromPreferences,
  MAX_CONCURRENCY,
  MIN_CONCURRENCY,
  parseNumericFields,
  type FieldErrors,
  type NumericFields,
} from './validation'

const SECTIONS: { id: SettingsSection; label: string }[] = [
  { id: 'general', label: 'General' },
  { id: 'appearance', label: 'Appearance' },
  { id: 'cache', label: 'Cache' },
  { id: 'transfers', label: 'Transfers' },
  { id: 'rclone', label: 'rclone' },
]

function Row({
  label,
  htmlFor,
  hint,
  error,
  children,
}: {
  label: string
  htmlFor?: string
  hint?: string
  error?: string
  children: React.ReactNode
}) {
  return (
    <div className="flex flex-col gap-1 py-2">
      <div className="flex items-center justify-between gap-4">
        <Label htmlFor={htmlFor} className="text-[13px] text-foreground">
          {label}
        </Label>
        {children}
      </div>
      {hint && <p className="text-xs text-muted-foreground">{hint}</p>}
      {error && (
        <p role="alert" className="text-xs text-destructive">
          {error}
        </p>
      )}
    </div>
  )
}

function PathValue({ value, empty }: { value: string | null | undefined; empty: string }) {
  return (
    <span className="min-w-0 truncate text-xs text-muted-foreground select-text" title={value ?? undefined}>
      {value ?? empty}
    </span>
  )
}

interface FormProps {
  prefs: Preferences
  onClose: () => void
}

function PreferencesForm({ prefs, onClose }: FormProps) {
  const section = useUiStore((s) => s.settingsSection)
  const reduceTransparency = useUiStore((s) => s.reduceTransparency)
  const setReduceTransparency = useUiStore((s) => s.setReduceTransparency)
  const { update, isSaving } = usePreferences()

  const [patch, setPatch] = useState<Partial<Preferences>>({})
  const [fields, setFields] = useState<NumericFields>(() => fieldsFromPreferences(prefs))
  const [fieldErrors, setFieldErrors] = useState<FieldErrors>({})
  const [saveError, setSaveError] = useState<ErrorDto | null>(null)
  const [saved, setSaved] = useState(false)

  const view: Preferences = { ...prefs, ...patch }
  const base = fieldsFromPreferences(prefs)
  const dirty =
    Object.keys(patch).length > 0 ||
    fields.concurrency !== base.concurrency ||
    fields.tempLimitGiB !== base.tempLimitGiB ||
    fields.tempMaxAgeHours !== base.tempMaxAgeHours

  const change = (p: Partial<Preferences>) => {
    setSaved(false)
    setPatch((cur) => ({ ...cur, ...p }))
  }
  const setField = (k: keyof NumericFields, v: string) => {
    setSaved(false)
    setFields((f) => ({ ...f, [k]: v }))
    setFieldErrors((e) => ({ ...e, [k]: undefined }))
  }

  const save = async () => {
    setSaveError(null)
    const parsed = parseNumericFields(fields, base)
    if (!parsed.ok) {
      setFieldErrors(parsed.errors)
      return
    }
    setFieldErrors({})
    try {
      await update({ ...patch, ...parsed.patch })
      setPatch({})
      setSaved(true)
    } catch (e) {
      setSaveError(toErrorDto(e))
    }
  }

  const showSave = section !== 'cache' && section !== 'rclone'

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="min-h-0 flex-1 overflow-y-auto px-4 py-2" role="tabpanel" aria-label={section}>
        {section === 'general' && (
          <div className="divide-y">
            <Row
              label="Restore tabs on launch"
              htmlFor="pref-restore"
              hint="Reopen the folders you had open last time."
            >
              <Switch
                id="pref-restore"
                checked={view.restoreTabs}
                onCheckedChange={(restoreTabs) => change({ restoreTabs })}
              />
            </Row>
            <Row
              label="Show hidden files"
              htmlFor="pref-hidden"
              hint="Files and folders whose names start with a dot."
            >
              <Switch
                id="pref-hidden"
                checked={view.showHidden}
                onCheckedChange={(showHidden) => change({ showHidden })}
              />
            </Row>
          </div>
        )}

        {section === 'appearance' && (
          <div className="divide-y">
            <Row label="Theme" htmlFor="pref-theme">
              <Select value={view.theme} onValueChange={(v) => change({ theme: v as ThemePreference })}>
                <SelectTrigger id="pref-theme" className="w-36" aria-label="Theme">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="system">System</SelectItem>
                  <SelectItem value="light">Light</SelectItem>
                  <SelectItem value="dark">Dark</SelectItem>
                </SelectContent>
              </Select>
            </Row>
            <Row
              label="Reduce transparency"
              htmlFor="pref-reduce"
              hint="Use solid surfaces instead of translucent glass. Applies immediately on this device."
            >
              <Switch id="pref-reduce" checked={reduceTransparency} onCheckedChange={setReduceTransparency} />
            </Row>
          </div>
        )}

        {section === 'cache' && <CacheSettings />}

        {section === 'transfers' && (
          <div className="divide-y">
            <Row
              label="Simultaneous transfers"
              htmlFor="pref-concurrency"
              hint={`Between ${MIN_CONCURRENCY} and ${MAX_CONCURRENCY}.`}
              error={fieldErrors.concurrency}
            >
              <Input
                id="pref-concurrency"
                type="number"
                inputMode="numeric"
                min={MIN_CONCURRENCY}
                max={MAX_CONCURRENCY}
                className="w-20"
                value={fields.concurrency}
                aria-invalid={!!fieldErrors.concurrency}
                onChange={(e) => setField('concurrency', e.target.value)}
              />
            </Row>
            <Row
              label="Temporary folder"
              hint="Where files are downloaded before opening. Files go in an rclone-atlas-temp subfolder. Empty uses the system default."
            >
              <div className="flex min-w-0 max-w-[60%] items-center gap-2">
                <PathValue value={view.tempDir} empty="System default" />
                <Button
                  variant="outline"
                  size="sm"
                  onClick={async () => {
                    const dir = await pickDirectory('Choose temporary folder')
                    if (dir) change({ tempDir: dir })
                  }}
                >
                  Choose…
                </Button>
                {view.tempDir && (
                  <Button variant="ghost" size="sm" onClick={() => change({ tempDir: null })}>
                    Reset
                  </Button>
                )}
              </div>
            </Row>
            <Row
              label="Temporary files limit (GiB)"
              htmlFor="pref-temp-limit"
              hint="Opening more files than this is refused until space is freed."
              error={fieldErrors.tempLimitGiB}
            >
              <Input
                id="pref-temp-limit"
                type="number"
                step="0.1"
                min="0.1"
                className="w-24"
                value={fields.tempLimitGiB}
                aria-invalid={!!fieldErrors.tempLimitGiB}
                onChange={(e) => setField('tempLimitGiB', e.target.value)}
              />
            </Row>
            <Row
              label="Delete temporary files after (hours)"
              htmlFor="pref-temp-age"
              error={fieldErrors.tempMaxAgeHours}
            >
              <Input
                id="pref-temp-age"
                type="number"
                min={1}
                className="w-24"
                value={fields.tempMaxAgeHours}
                aria-invalid={!!fieldErrors.tempMaxAgeHours}
                onChange={(e) => setField('tempMaxAgeHours', e.target.value)}
              />
            </Row>
          </div>
        )}

        {section === 'rclone' && <RcloneSection />}
      </div>

      {showSave && (
        <div className="flex items-center justify-end gap-3 border-t px-4 py-2">
          {saveError && (
            <p role="alert" className="mr-auto text-xs text-destructive select-text">
              {saveError.message}
            </p>
          )}
          {saved && !dirty && <span className="text-xs text-muted-foreground">Saved</span>}
          <Button variant="ghost" disabled={!dirty || isSaving} onClick={onClose}>
            Cancel
          </Button>
          <Button disabled={!dirty || isSaving} onClick={save}>
            {isSaving && <Spinner className="text-primary-foreground" />} Save
          </Button>
        </div>
      )}
    </div>
  )
}

// Exhaustive over SetupPhase: adding a phase fails to compile until handled.
const PHASE_LABEL: Record<SetupPhase, string> = {
  detecting: 'detecting',
  rcloneMissing: 'rcloneMissing',
  needsConfigPassword: 'needsConfigPassword',
  starting: 'starting',
  ready: 'Running',
  failed: 'Failed',
  stopped: 'Stopped',
}
const PHASE_TONE: Record<SetupPhase, 'success' | 'danger' | 'warning' | 'neutral'> = {
  detecting: 'warning',
  rcloneMissing: 'warning',
  needsConfigPassword: 'warning',
  starting: 'warning',
  ready: 'success',
  failed: 'danger',
  stopped: 'neutral',
}

function RcloneSection() {
  const qc = useQueryClient()
  const setup = useSetupStatus()
  const { status } = setup
  const [error, setError] = useState<ErrorDto | null>(null)
  const [busy, setBusy] = useState(false)

  const run = async (fn: () => Promise<unknown>) => {
    setError(null)
    setBusy(true)
    try {
      await fn()
      // rclone path / config path are persisted in preferences by the backend.
      await qc.invalidateQueries({ queryKey: PREFERENCES_KEY })
    } catch (e) {
      setError(toErrorDto(e))
    } finally {
      setBusy(false)
    }
  }
  const choose = (picker: () => Promise<string | null>, apply: (p: string) => Promise<unknown>) =>
    run(async () => {
      const p = await picker()
      if (p) await apply(p)
    })

  if (!status) return <Spinner />
  const stateLabel = PHASE_LABEL[status.phase]
  const problem = error ?? (status.phase === 'failed' ? status.error : null)

  return (
    <div className="divide-y">
      <Row label="Status">
        <span className="flex items-center gap-2 text-[13px]">
          <StatusDot tone={PHASE_TONE[status.phase]} />
          {stateLabel}
        </span>
      </Row>
      <Row
        label="Version"
        hint={
          status.rclone && !status.rclone.supported
            ? 'This rclone version is older than Rclone Atlas supports.'
            : undefined
        }
      >
        <span className="text-xs text-muted-foreground select-text">
          {status.rclone?.version ?? 'Unknown'}
        </span>
      </Row>
      <Row label="Executable">
        <div className="flex min-w-0 max-w-[65%] items-center gap-2">
          <PathValue value={status.rclone?.executable ?? status.customExecutable} empty="Not found" />
          <Button
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() => choose(pickRcloneExecutable, (p) => setup.setRclonePath(p))}
          >
            Choose…
          </Button>
          {status.customExecutable && (
            <Button
              variant="ghost"
              size="sm"
              disabled={busy}
              onClick={() => run(() => setup.setRclonePath(null))}
            >
              Use PATH
            </Button>
          )}
        </div>
      </Row>
      <Row label="Config file">
        <div className="flex min-w-0 max-w-[65%] items-center gap-2">
          <PathValue value={status.customConfigPath ?? status.configPath} empty="rclone default" />
          <Button
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() => choose(pickConfigFile, (p) => setup.setRcloneConfigPath(p))}
          >
            Choose…
          </Button>
          {status.customConfigPath && (
            <Button
              variant="ghost"
              size="sm"
              disabled={busy}
              onClick={() => run(() => setup.setRcloneConfigPath(null))}
            >
              Default
            </Button>
          )}
        </div>
      </Row>
      <div className="flex flex-col gap-2 py-3">
        {problem && (
          <p role="alert" className="text-xs text-destructive select-text">
            {problem.message}
          </p>
        )}
        <div>
          <Button variant="outline" disabled={busy} onClick={() => run(() => setup.retry())}>
            Retry
          </Button>
        </div>
      </div>
    </div>
  )
}

export function SettingsView() {
  const open = useUiStore((s) => s.settingsOpen)
  const section = useUiStore((s) => s.settingsSection)
  const openSettings = useUiStore((s) => s.openSettings)
  const closeSettings = useUiStore((s) => s.closeSettings)
  const { preferences, isLoading, error } = usePreferences()

  return (
    <Dialog open={open} onOpenChange={(o) => !o && closeSettings()}>
      <DialogContent className="flex h-[480px] max-w-2xl gap-0 p-0" showClose>
        <nav aria-label="Settings sections" className="flex w-40 shrink-0 flex-col gap-0.5 border-r p-2">
          <DialogTitle className="px-2 pt-1 pb-2">Settings</DialogTitle>
          <DialogDescription className="sr-only">Application preferences</DialogDescription>
          {SECTIONS.map((s) => (
            <button
              key={s.id}
              type="button"
              aria-current={section === s.id ? 'page' : undefined}
              onClick={() => openSettings(s.id)}
              className={cn(
                'rounded-md px-2 py-1 text-left text-[13px] outline-none focus-visible:ring-2 focus-visible:ring-ring/70',
                section === s.id ? 'bg-selection text-selection-foreground' : 'hover:bg-hover',
              )}
            >
              {s.label}
            </button>
          ))}
        </nav>
        {preferences ? (
          <PreferencesForm prefs={preferences} onClose={closeSettings} />
        ) : (
          <div className="flex flex-1 items-center justify-center p-4 text-xs text-muted-foreground">
            {isLoading ? <Spinner /> : (error?.message ?? 'Preferences are unavailable.')}
          </div>
        )}
      </DialogContent>
    </Dialog>
  )
}
