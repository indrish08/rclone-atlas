// Hand-written mirror of crates/atlas-core/src/models.rs (serde camelCase).
// Change both together. Byte counts are `number` when <= 2^53-1, else a
// decimal string (see `ByteCount`); use helpers in `@/lib/bytes`.

export type Timestamp = number // unix epoch ms
export type ByteCount = number | string

export type ErrorKind =
  | 'rcloneNotFound'
  | 'invalidConfig'
  | 'configPasswordRequired'
  | 'authFailed'
  | 'remoteUnavailable'
  | 'timeout'
  | 'rateLimited'
  | 'unsupported'
  | 'permissionDenied'
  | 'notFound'
  | 'conflict'
  | 'diskFull'
  | 'rcTerminated'
  | 'database'
  | 'transfer'
  | 'tempFile'
  | 'invalidInput'
  | 'cancelled'
  | 'rclone'
  | 'internal'

export interface ErrorDto {
  kind: ErrorKind
  message: string
  retryable: boolean
  retryAfterMs?: number
}

/** `remote` has no colon; `path` is canonical ('' = root, '/'-separated). */
export interface RemotePath {
  remote: string
  path: string
}

export interface FileEntry {
  name: string
  path: string
  isDir: boolean
  size: ByteCount | null
  modTime: Timestamp | null
  mimeType: string | null
  providerId: string | null
}

export type CacheState = 'notIndexed' | 'fresh' | 'stale' | 'refreshing' | 'offlineCached' | 'refreshFailed'

export interface DirectoryListing {
  location: RemotePath
  entries: FileEntry[]
  state: CacheState
  lastRefreshedAt: Timestamp | null
  lastAttemptAt: Timestamp | null
  generation: number
  error: ErrorDto | null
}

export interface DirectoryStatus {
  location: RemotePath
  state: CacheState
  lastRefreshedAt: Timestamp | null
  generation: number
  error: ErrorDto | null
}

export type RemoteStatus = 'unknown' | 'online' | 'offline' | 'error'

export interface RemoteCapabilities {
  serverSideCopy: boolean
  serverSideMove: boolean
  serverSideDirMove: boolean
  purge: boolean
  caseInsensitive: boolean
  canHaveEmptyDirectories: boolean
  usesTrash: boolean | null
  hashes: string[]
  precisionNs: number | null
}

export interface Remote {
  name: string
  backendType: string | null
  status: RemoteStatus
  lastSuccessAt: Timestamp | null
  lastError: ErrorDto | null
  hasCache: boolean
  capabilities: RemoteCapabilities | null
}

export interface RcloneInfo {
  executable: string
  version: string
  supported: boolean
}

export type SetupPhase = 'detecting' | 'rcloneMissing' | 'needsConfigPassword' | 'starting' | 'ready' | 'failed'

export interface SetupStatus {
  phase: SetupPhase
  rclone: RcloneInfo | null
  configPath: string | null
  customExecutable: string | null
  customConfigPath: string | null
  error: ErrorDto | null
}

export type Endpoint = { type: 'local'; path: string } | { type: 'remote'; location: RemotePath }

export type TransferKind = 'upload' | 'download' | 'copy' | 'move' | 'open'
export type TransferState =
  | 'queued'
  | 'starting'
  | 'running'
  | 'completed'
  | 'failed'
  | 'cancelling'
  | 'cancelled'
  | 'interrupted'
export type ConflictPolicy = 'error' | 'skip' | 'replace' | 'keepBoth'

export interface TransferRequest {
  kind: TransferKind
  sources: Endpoint[]
  /** Destination directory. */
  destination: Endpoint
  conflict: ConflictPolicy
}

export interface ConflictInfo {
  source: Endpoint
  destination: Endpoint
  destinationIsDir: boolean
  destinationSize: ByteCount | null
  destinationModTime: Timestamp | null
}

export interface TransferJob {
  id: string
  kind: TransferKind
  source: Endpoint
  destination: Endpoint
  label: string
  isDir: boolean
  state: TransferState
  bytes: ByteCount
  totalBytes: ByteCount | null
  speed: number | null
  averageSpeed: number | null
  etaSecs: number | null
  elapsedMs: number | null
  currentFile: string | null
  filesDone: number | null
  filesTotal: number | null
  error: ErrorDto | null
  createdAt: Timestamp
  startedAt: Timestamp | null
  completedAt: Timestamp | null
  retryable: boolean
}

export interface ThroughputSample {
  at: Timestamp
  uploadBps: number
  downloadBps: number
  otherBps: number
  activeJobs: number
}

export interface DeleteFailure {
  location: RemotePath
  error: ErrorDto
}
export interface DeleteReport {
  deleted: RemotePath[]
  failed: DeleteFailure[]
}

export type OpenFileResult =
  | { status: 'started'; jobId: string }
  | { status: 'needsConfirmation'; reason: string }

export interface TempUsage {
  directory: string
  bytes: ByteCount
  files: number
  limitBytes: ByteCount
}

export interface TransferHistoryEntry {
  id: string
  kind: TransferKind
  source: string
  destination: string
  state: TransferState
  bytes: ByteCount
  createdAt: Timestamp
  startedAt: Timestamp | null
  completedAt: Timestamp | null
  error: string | null
}

export type SearchScope =
  | { type: 'all' }
  | { type: 'remote'; remote: string }
  | { type: 'directory'; location: RemotePath }

export type EntryKindFilter = 'any' | 'files' | 'directories'

export interface CacheSearchQuery {
  text: string
  scope: SearchScope
  kind: EntryKindFilter
  extensions: string[]
  minSize: ByteCount | null
  maxSize: ByteCount | null
  modifiedAfter: Timestamp | null
  modifiedBefore: Timestamp | null
  limit: number
}

export interface SearchResult {
  remote: string
  entry: FileEntry
  indexedAt: Timestamp | null
}

export type LiveSearchEvent =
  | { type: 'results'; searchId: string; results: SearchResult[] }
  | { type: 'progress'; searchId: string; directoriesScanned: number }
  | { type: 'finished'; searchId: string; cancelled: boolean; error: ErrorDto | null }

export interface RemoteCacheStats {
  remote: string
  directories: number
  entries: number
  lastRefreshedAt: Timestamp | null
}

export interface CacheStats {
  directories: number
  entries: number
  databaseBytes: ByteCount
  remotes: RemoteCacheStats[]
}

export type CacheClearScope =
  | { type: 'directory'; location: RemotePath }
  | { type: 'remote'; remote: string }
  | { type: 'all'; confirmed: boolean }

export interface Bookmark {
  id: number
  location: RemotePath
  name: string
  position: number
  createdAt: Timestamp
}

export type ThemePreference = 'system' | 'light' | 'dark'

export type CacheTtl = { mode: 'after'; seconds: number } | { mode: 'always' } | { mode: 'manual' }

export interface Preferences {
  theme: ThemePreference
  cacheTtl: CacheTtl
  transferConcurrency: number
  rclonePath: string | null
  rcloneConfigPath: string | null
  tempDir: string | null
  tempLimitBytes: ByteCount
  tempMaxAgeHours: number
  restoreTabs: boolean
  showHidden: boolean
}

export interface TabSession {
  id: string
  location: RemotePath
}

export interface SessionState {
  tabs: TabSession[]
  activeTabId: string | null
}
