import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'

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
import { Input } from '@/components/ui/input'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import {
  choiceToTtl,
  parseCustomMinutes,
  TTL_PRESETS,
  ttlToChoice,
  type TtlChoice,
} from '@/features/cache/ttl'
import { formatAgo } from '@/features/search/format'
import { formatBytes } from '@/lib/bytes'
import { api, toErrorDto } from '@/lib/ipc'
import { displayPath } from '@/lib/paths'
import { useActiveLocation } from '@/stores/tabs'
import type { CacheClearScope, Preferences, TempUsage } from '@/types/ipc'

const PREFS_KEY = ['preferences'] as const
const STATS_KEY = ['cache', 'stats'] as const
const TEMP_KEY = ['temp', 'usage'] as const

export function CacheSettings() {
  const client = useQueryClient()
  const location = useActiveLocation()
  const prefs = useQuery({ queryKey: PREFS_KEY, queryFn: api.getPreferences })
  const stats = useQuery({ queryKey: STATS_KEY, queryFn: api.getCacheStats })
  const temp = useQuery({ queryKey: TEMP_KEY, queryFn: api.getTempUsage })

  const [customMode, setCustomMode] = useState(false)
  const [customDraft, setCustomDraft] = useState<string | null>(null)
  const [confirmAll, setConfirmAll] = useState(false)

  // Read-modify-write so other preferences are never overwritten with stale data.
  const savePrefs = useMutation({
    mutationFn: async (patch: Partial<Preferences>) => {
      const current = await api.getPreferences()
      return api.setPreferences({ ...current, ...patch })
    },
    onSuccess: (saved) => client.setQueryData(PREFS_KEY, saved),
  })
  const clearCache = useMutation({
    mutationFn: (scope: CacheClearScope) => api.clearCache(scope),
    onSettled: () => client.invalidateQueries({ queryKey: STATS_KEY }),
  })
  const refreshDir = useMutation({
    mutationFn: () => (location ? api.refreshDirectory(location) : Promise.resolve()),
    onSettled: () => client.invalidateQueries({ queryKey: STATS_KEY }),
  })
  const clearTemp = useMutation({
    mutationFn: () => api.clearTempFiles(null),
    onSuccess: (usage: TempUsage) => client.setQueryData(TEMP_KEY, usage),
  })

  const ttl = prefs.data?.cacheTtl
  const derived = ttl ? ttlToChoice(ttl) : '900'
  const choice: TtlChoice = customMode ? 'custom' : derived
  const customMinutes = customDraft ?? (ttl?.mode === 'after' ? String(Math.round(ttl.seconds / 60)) : '15')
  const customValid = parseCustomMinutes(customMinutes)

  const error = [
    prefs.error,
    stats.error,
    temp.error,
    savePrefs.error,
    clearCache.error,
    refreshDir.error,
    clearTemp.error,
  ].find(Boolean)

  const onChoice = (v: string) => {
    if (v === 'custom') {
      setCustomMode(true)
      return
    }
    setCustomMode(false)
    setCustomDraft(null)
    savePrefs.mutate({ cacheTtl: choiceToTtl(v as Exclude<TtlChoice, 'custom'>) })
  }

  return (
    <div className="flex flex-col gap-6">
      {error && (
        <p role="alert" className="text-xs text-destructive">
          {toErrorDto(error).message}
        </p>
      )}

      <section aria-labelledby="cache-expiry" className="flex flex-col gap-2">
        <h3 id="cache-expiry" className="text-sm font-semibold">
          Cache expiry
        </h3>
        <p className="text-xs text-muted-foreground">
          Cached folder listings are shown instantly. When they expire they are re-checked in the background;
          they are never deleted automatically.
        </p>
        <div className="flex items-center gap-2">
          <Select value={choice} onValueChange={onChoice} disabled={!ttl}>
            <SelectTrigger aria-label="Cache expiry" className="w-60">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {TTL_PRESETS.map((p) => (
                <SelectItem key={p.value} value={p.value}>
                  {p.label}
                </SelectItem>
              ))}
              <SelectItem value="custom">Custom…</SelectItem>
              <SelectItem value="always">Always revalidate</SelectItem>
              <SelectItem value="manual">Manual refresh only</SelectItem>
            </SelectContent>
          </Select>
          {choice === 'custom' && (
            <>
              <Input
                aria-label="Custom expiry in minutes"
                inputMode="numeric"
                value={customMinutes}
                onChange={(e) => setCustomDraft(e.target.value)}
                className="w-20"
              />
              <span className="text-xs text-muted-foreground">minutes</span>
              <Button
                size="sm"
                disabled={customValid === null || savePrefs.isPending}
                onClick={() => {
                  if (customValid === null) return
                  savePrefs.mutate({ cacheTtl: { mode: 'after', seconds: customValid * 60 } })
                  setCustomMode(false)
                  setCustomDraft(null)
                }}
              >
                Apply
              </Button>
            </>
          )}
        </div>
      </section>

      <section aria-labelledby="cache-stats" className="flex flex-col gap-2">
        <h3 id="cache-stats" className="text-sm font-semibold">
          Cache contents
        </h3>
        {stats.data && (
          <>
            <p className="text-xs text-muted-foreground">
              {stats.data.directories} folders, {stats.data.entries} entries, database{' '}
              {formatBytes(stats.data.databaseBytes)}
            </p>
            {stats.data.remotes.length > 0 && (
              <table className="w-full text-left text-xs">
                <thead className="text-muted-foreground">
                  <tr>
                    <th className="py-1 font-medium">Remote</th>
                    <th className="py-1 font-medium">Folders</th>
                    <th className="py-1 font-medium">Entries</th>
                    <th className="py-1 font-medium">Last refresh</th>
                    <th className="py-1" />
                  </tr>
                </thead>
                <tbody>
                  {stats.data.remotes.map((r) => (
                    <tr key={r.remote} className="border-t border-border">
                      <td className="py-1">{r.remote}</td>
                      <td className="py-1">{r.directories}</td>
                      <td className="py-1">{r.entries}</td>
                      <td className="py-1">{formatAgo(r.lastRefreshedAt)}</td>
                      <td className="py-1 text-right">
                        <Button
                          size="sm"
                          variant="ghost"
                          aria-label={`Clear cache for ${r.remote}`}
                          onClick={() => clearCache.mutate({ type: 'remote', remote: r.remote })}
                        >
                          Clear
                        </Button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </>
        )}
        <div className="flex flex-wrap gap-2">
          <Button size="sm" variant="outline" disabled={!location} onClick={() => refreshDir.mutate()}>
            Refresh current folder
          </Button>
          <Button
            size="sm"
            variant="outline"
            disabled={!location}
            title={location ? displayPath(location) : undefined}
            onClick={() => location && clearCache.mutate({ type: 'directory', location })}
          >
            Clear current folder cache
          </Button>
          <Button size="sm" variant="destructive" onClick={() => setConfirmAll(true)}>
            Clear all cache…
          </Button>
        </div>
      </section>

      <section aria-labelledby="temp-files" className="flex flex-col gap-2">
        <h3 id="temp-files" className="text-sm font-semibold">
          Temporary downloads
        </h3>
        {temp.data && (
          <p className="text-xs text-muted-foreground">
            {formatBytes(temp.data.bytes)} in {temp.data.files} file{temp.data.files === 1 ? '' : 's'} (limit{' '}
            {formatBytes(temp.data.limitBytes)})
          </p>
        )}
        <div>
          <Button
            size="sm"
            variant="outline"
            disabled={clearTemp.isPending}
            onClick={() => clearTemp.mutate()}
          >
            Clear temporary downloads
          </Button>
        </div>
      </section>

      <AlertDialog open={confirmAll} onOpenChange={setConfirmAll}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Clear all cached listings?</AlertDialogTitle>
            <AlertDialogDescription>
              This removes the local index of every folder you have opened. Your files on the remotes are not
              affected. Folders will be listed again from the remote the next time you open them.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Cancel</AlertDialogCancel>
            <AlertDialogAction
              destructive
              onClick={() => clearCache.mutate({ type: 'all', confirmed: true })}
            >
              Clear all cache
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  )
}
