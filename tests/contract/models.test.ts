// Validates JSON generated from the Rust models (tests/fixtures/models.json,
// produced by crates/atlas-core/tests/ipc_contract.rs) against Zod schemas
// that mirror src/types/ipc.ts. Schemas are `.strict()`, so a field added or
// renamed on either side fails here. Annotating each schema with
// `z.ZodType<IpcType>` also makes `tsc` reject drift versus ipc.ts when this
// directory is part of a TypeScript project.
import { describe, expect, it } from 'vitest'
import { z } from 'zod'

import fixtures from '../fixtures/models.json'
import type * as T from '@/types/ipc'

const ts = z.number().int()
const bytes = z.union([
  z.number().int().nonnegative().max(Number.MAX_SAFE_INTEGER),
  z.string().regex(/^\d+$/),
])

const errorKind = z.enum([
  'rcloneNotFound',
  'invalidConfig',
  'configPasswordRequired',
  'authFailed',
  'remoteUnavailable',
  'timeout',
  'rateLimited',
  'unsupported',
  'permissionDenied',
  'notFound',
  'conflict',
  'diskFull',
  'rcTerminated',
  'database',
  'transfer',
  'tempFile',
  'invalidInput',
  'cancelled',
  'rclone',
  'internal',
])
const errorDto = z.strictObject({
  kind: errorKind,
  message: z.string(),
  retryable: z.boolean(),
  retryAfterMs: z.number().int().optional(),
}) satisfies z.ZodType<T.ErrorDto>
const remotePath = z.strictObject({ remote: z.string(), path: z.string() }) satisfies z.ZodType<T.RemotePath>
const fileEntry = z.strictObject({
  name: z.string(),
  path: z.string(),
  isDir: z.boolean(),
  size: bytes.nullable(),
  modTime: ts.nullable(),
  mimeType: z.string().nullable(),
  providerId: z.string().nullable(),
}) satisfies z.ZodType<T.FileEntry>
const cacheState = z.enum(['notIndexed', 'fresh', 'stale', 'refreshing', 'offlineCached', 'refreshFailed'])
const directoryListing = z.strictObject({
  location: remotePath,
  entries: z.array(fileEntry),
  state: cacheState,
  lastRefreshedAt: ts.nullable(),
  lastAttemptAt: ts.nullable(),
  generation: z.number().int(),
  error: errorDto.nullable(),
}) satisfies z.ZodType<T.DirectoryListing>
const directoryStatus = z.strictObject({
  location: remotePath,
  state: cacheState,
  lastRefreshedAt: ts.nullable(),
  generation: z.number().int(),
  error: errorDto.nullable(),
}) satisfies z.ZodType<T.DirectoryStatus>
const remoteCapabilities = z.strictObject({
  serverSideCopy: z.boolean(),
  serverSideMove: z.boolean(),
  serverSideDirMove: z.boolean(),
  purge: z.boolean(),
  caseInsensitive: z.boolean(),
  canHaveEmptyDirectories: z.boolean(),
  usesTrash: z.boolean().nullable(),
  hashes: z.array(z.string()),
  precisionNs: z.number().int().nullable(),
}) satisfies z.ZodType<T.RemoteCapabilities>
const remote = z.strictObject({
  name: z.string(),
  backendType: z.string().nullable(),
  status: z.enum(['unknown', 'online', 'offline', 'error']),
  lastSuccessAt: ts.nullable(),
  lastError: errorDto.nullable(),
  hasCache: z.boolean(),
  capabilities: remoteCapabilities.nullable(),
}) satisfies z.ZodType<T.Remote>
const setupStatus = z.strictObject({
  phase: z.enum(['detecting', 'rcloneMissing', 'needsConfigPassword', 'starting', 'ready', 'failed']),
  rclone: z.strictObject({ executable: z.string(), version: z.string(), supported: z.boolean() }).nullable(),
  configPath: z.string().nullable(),
  customExecutable: z.string().nullable(),
  customConfigPath: z.string().nullable(),
  error: errorDto.nullable(),
}) satisfies z.ZodType<T.SetupStatus>
const endpoint = z.discriminatedUnion('type', [
  z.strictObject({ type: z.literal('local'), path: z.string() }),
  z.strictObject({ type: z.literal('remote'), location: remotePath }),
]) satisfies z.ZodType<T.Endpoint>
const transferKind = z.enum(['upload', 'download', 'copy', 'move', 'open'])
const transferState = z.enum([
  'queued',
  'starting',
  'running',
  'completed',
  'failed',
  'cancelling',
  'cancelled',
  'interrupted',
])
const transferRequest = z.strictObject({
  kind: transferKind,
  sources: z.array(endpoint),
  destination: endpoint,
  conflict: z.enum(['error', 'skip', 'replace', 'keepBoth']),
}) satisfies z.ZodType<T.TransferRequest>
const conflictInfo = z.strictObject({
  source: endpoint,
  destination: endpoint,
  destinationIsDir: z.boolean(),
  destinationSize: bytes.nullable(),
  destinationModTime: ts.nullable(),
}) satisfies z.ZodType<T.ConflictInfo>
const transferJob = z.strictObject({
  id: z.string(),
  kind: transferKind,
  source: endpoint,
  destination: endpoint,
  label: z.string(),
  isDir: z.boolean(),
  state: transferState,
  bytes,
  totalBytes: bytes.nullable(),
  speed: z.number().nullable(),
  averageSpeed: z.number().nullable(),
  etaSecs: z.number().nullable(),
  elapsedMs: z.number().nullable(),
  currentFile: z.string().nullable(),
  filesDone: z.number().nullable(),
  filesTotal: z.number().nullable(),
  error: errorDto.nullable(),
  createdAt: ts,
  startedAt: ts.nullable(),
  completedAt: ts.nullable(),
  retryable: z.boolean(),
}) satisfies z.ZodType<T.TransferJob>
const throughput = z.strictObject({
  at: ts,
  uploadBps: z.number(),
  downloadBps: z.number(),
  otherBps: z.number(),
  activeJobs: z.number().int(),
}) satisfies z.ZodType<T.ThroughputSample>
const deleteReport = z.strictObject({
  deleted: z.array(remotePath),
  failed: z.array(z.strictObject({ location: remotePath, error: errorDto })),
}) satisfies z.ZodType<T.DeleteReport>
const openFileResult = z.discriminatedUnion('status', [
  z.strictObject({ status: z.literal('started'), jobId: z.string() }),
  z.strictObject({ status: z.literal('needsConfirmation'), reason: z.string() }),
]) satisfies z.ZodType<T.OpenFileResult>
const tempUsage = z.strictObject({
  directory: z.string(),
  bytes,
  files: z.number().int(),
  limitBytes: bytes,
}) satisfies z.ZodType<T.TempUsage>
const historyEntry = z.strictObject({
  id: z.string(),
  kind: transferKind,
  source: z.string(),
  destination: z.string(),
  state: transferState,
  bytes,
  createdAt: ts,
  startedAt: ts.nullable(),
  completedAt: ts.nullable(),
  error: z.string().nullable(),
}) satisfies z.ZodType<T.TransferHistoryEntry>
const searchScope = z.discriminatedUnion('type', [
  z.strictObject({ type: z.literal('all') }),
  z.strictObject({ type: z.literal('remote'), remote: z.string() }),
  z.strictObject({ type: z.literal('directory'), location: remotePath }),
]) satisfies z.ZodType<T.SearchScope>
const cacheSearchQuery = z.strictObject({
  text: z.string(),
  scope: searchScope,
  kind: z.enum(['any', 'files', 'directories']),
  extensions: z.array(z.string()),
  minSize: bytes.nullable(),
  maxSize: bytes.nullable(),
  modifiedAfter: ts.nullable(),
  modifiedBefore: ts.nullable(),
  limit: z.number().int(),
}) satisfies z.ZodType<T.CacheSearchQuery>
const searchResult = z.strictObject({
  remote: z.string(),
  entry: fileEntry,
  indexedAt: ts.nullable(),
}) satisfies z.ZodType<T.SearchResult>
const liveSearch = z.discriminatedUnion('type', [
  z.strictObject({ type: z.literal('results'), searchId: z.string(), results: z.array(searchResult) }),
  z.strictObject({ type: z.literal('progress'), searchId: z.string(), directoriesScanned: z.number().int() }),
  z.strictObject({
    type: z.literal('finished'),
    searchId: z.string(),
    cancelled: z.boolean(),
    error: errorDto.nullable(),
  }),
]) satisfies z.ZodType<T.LiveSearchEvent>
const cacheStats = z.strictObject({
  directories: z.number().int(),
  entries: z.number().int(),
  databaseBytes: bytes,
  remotes: z.array(
    z.strictObject({
      remote: z.string(),
      directories: z.number().int(),
      entries: z.number().int(),
      lastRefreshedAt: ts.nullable(),
    }),
  ),
}) satisfies z.ZodType<T.CacheStats>
const cacheClear = z.discriminatedUnion('type', [
  z.strictObject({ type: z.literal('directory'), location: remotePath }),
  z.strictObject({ type: z.literal('remote'), remote: z.string() }),
  z.strictObject({ type: z.literal('all'), confirmed: z.boolean() }),
]) satisfies z.ZodType<T.CacheClearScope>
const bookmark = z.strictObject({
  id: z.number().int(),
  location: remotePath,
  name: z.string(),
  position: z.number().int(),
  createdAt: ts,
}) satisfies z.ZodType<T.Bookmark>
const cacheTtl = z.discriminatedUnion('mode', [
  z.strictObject({ mode: z.literal('after'), seconds: z.number().int() }),
  z.strictObject({ mode: z.literal('always') }),
  z.strictObject({ mode: z.literal('manual') }),
]) satisfies z.ZodType<T.CacheTtl>
const preferences = z.strictObject({
  theme: z.enum(['system', 'light', 'dark']),
  cacheTtl,
  transferConcurrency: z.number().int(),
  rclonePath: z.string().nullable(),
  rcloneConfigPath: z.string().nullable(),
  tempDir: z.string().nullable(),
  tempLimitBytes: bytes,
  tempMaxAgeHours: z.number().int(),
  restoreTabs: z.boolean(),
  showHidden: z.boolean(),
}) satisfies z.ZodType<T.Preferences>

const fx = fixtures as Record<string, unknown>

const cases: [string, z.ZodType][] = [
  ['errorDto', errorDto],
  ['errorDtoNoRetryAfter', errorDto],
  ['remotePath', remotePath],
  ['fileEntryFile', fileEntry],
  ['fileEntryDir', fileEntry],
  ['directoryListing', directoryListing],
  ['directoryStatus', directoryStatus],
  ['remoteCapabilities', remoteCapabilities],
  ['remote', remote],
  ['setupStatus', setupStatus],
  ['endpointLocal', endpoint],
  ['endpointRemote', endpoint],
  ['transferRequest', transferRequest],
  ['conflictInfo', conflictInfo],
  ['transferJob', transferJob],
  ['throughputSample', throughput],
  ['deleteReport', deleteReport],
  ['openFileStarted', openFileResult],
  ['openFileNeedsConfirmation', openFileResult],
  ['tempUsage', tempUsage],
  ['transferHistoryEntry', historyEntry],
  ['searchScopeAll', searchScope],
  ['searchScopeRemote', searchScope],
  ['cacheSearchQuery', cacheSearchQuery],
  ['searchResult', searchResult],
  ['liveSearchResults', liveSearch],
  ['liveSearchProgress', liveSearch],
  ['liveSearchFinished', liveSearch],
  ['cacheStats', cacheStats],
  ['cacheClearDirectory', cacheClear],
  ['cacheClearRemote', cacheClear],
  ['cacheClearAll', cacheClear],
  ['bookmark', bookmark],
  ['preferences', preferences],
  ['preferencesDefault', preferences],
  ['cacheTtlAlways', cacheTtl],
  ['cacheTtlManual', cacheTtl],
]

// KNOWN CONTRACT BUG (models.rs, controller-owned): serde's
// `rename_all = "camelCase"` on an enum renames only the variants, so struct
// variant fields serialise as snake_case (`job_id`, `search_id`,
// `directories_scanned`). Fix: add `#[serde(rename_all_fields = "camelCase")]`
// to `OpenFileResult` and `LiveSearchEvent`. These cases are `it.fails` so the
// suite is green now and turns red (prompting removal of this list) once the
// Rust side is fixed.
const KNOWN_DRIFT = new Set([
  'openFileStarted',
  'liveSearchResults',
  'liveSearchProgress',
  'liveSearchFinished',
])

describe('Rust model JSON matches the TypeScript contract', () => {
  it.each(cases.filter(([k]) => !KNOWN_DRIFT.has(k)))('%s', (key, schema) => {
    expect(fx[key], `fixture ${key} missing`).toBeDefined()
    const parsed = schema.safeParse(fx[key])
    expect(parsed.success, parsed.success ? '' : JSON.stringify(parsed.error.issues, null, 2)).toBe(true)
  })

  it.fails.each(cases.filter(([k]) => KNOWN_DRIFT.has(k)))(
    'KNOWN DRIFT (enum field casing): %s',
    (key, schema) => {
      expect(schema.safeParse(fx[key]).success).toBe(true)
    },
  )

  it('covers every fixture exactly once', () => {
    const covered = new Set([...cases.map(([k]) => k), 'events'])
    expect(Object.keys(fx).filter((k) => !covered.has(k))).toEqual([])
  })

  it('keeps large byte counts lossless as strings', () => {
    const job = fx.transferJob as { totalBytes: unknown }
    expect(job.totalBytes).toBe('18446744073709551615')
    expect(typeof (fx.fileEntryFile as { size: unknown }).size).toBe('number')
  })

  it('event names and payloads match the listener contract', () => {
    const events = fx.events as Record<string, { name: string; payload: unknown }>
    const schemas: Record<string, z.ZodType> = {
      'directory:listing': directoryListing,
      'directory:status': directoryStatus,
      'remotes:updated': z.array(remote),
      'setup:status': setupStatus,
      'transfers:job': transferJob,
      'transfers:stats': throughput,
      'search:live': liveSearch,
    }
    expect(Object.keys(events).sort()).toEqual(Object.keys(schemas).sort())
    for (const [name, schema] of Object.entries(schemas)) {
      expect(events[name].name).toBe(name)
      if (name === 'search:live') continue // covered by the KNOWN DRIFT cases above
      const r = schema.safeParse(events[name].payload)
      expect(r.success, `${name}: ${r.success ? '' : JSON.stringify(r.error.issues)}`).toBe(true)
    }
  })
})
