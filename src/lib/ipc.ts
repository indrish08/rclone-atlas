// The IPC contract. Every backend command and event the UI uses is declared
// here, and only here. Rust implements each command in src-tauri/src/commands
// with the same snake_case name; argument keys are camelCase on this side
// (Tauri maps them to snake_case Rust parameters).
//
// Commands reject with an `ErrorDto` (see `isErrorDto`).

import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

import type {
  Bookmark,
  CacheClearScope,
  CacheSearchQuery,
  CacheStats,
  ConflictInfo,
  DeleteReport,
  DirectoryListing,
  DirectoryStatus,
  ErrorDto,
  LiveSearchEvent,
  OpenFileResult,
  Preferences,
  Remote,
  RemoteCapabilities,
  RemotePath,
  SearchResult,
  SearchScope,
  SessionState,
  SetupStatus,
  TempUsage,
  ThroughputSample,
  TransferHistoryEntry,
  TransferJob,
  TransferRequest,
} from '@/types/ipc'

export function isErrorDto(e: unknown): e is ErrorDto {
  return typeof e === 'object' && e !== null && 'kind' in e && 'message' in e
}

/** Normalise anything thrown by `invoke` into an ErrorDto. */
export function toErrorDto(e: unknown): ErrorDto {
  if (isErrorDto(e)) return e
  return { kind: 'internal', message: e instanceof Error ? e.message : String(e), retryable: false }
}

export const api = {
  // --- setup / rclone ------------------------------------------------------
  getSetupStatus: () => invoke<SetupStatus>('get_setup_status'),
  /** Re-run discovery and (re)start the RC daemon. */
  retrySetup: () => invoke<SetupStatus>('retry_setup'),
  /** `null` = discover from PATH. Persists to preferences, restarts rclone. */
  setRclonePath: (path: string | null) => invoke<SetupStatus>('set_rclone_path', { path }),
  /** `null` = rclone default. Persists to preferences, restarts rclone. */
  setRcloneConfigPath: (path: string | null) => invoke<SetupStatus>('set_rclone_config_path', { path }),
  /** Encrypted config password: kept in backend memory only, never persisted. */
  unlockConfig: (password: string) => invoke<SetupStatus>('unlock_config', { password }),

  // --- remotes -------------------------------------------------------------
  listRemotes: () => invoke<Remote[]>('list_remotes'),
  getRemoteCapabilities: (remote: string) =>
    invoke<RemoteCapabilities>('get_remote_capabilities', { remote }),

  // --- directories (cache-first) ------------------------------------------
  /** Returns cached data immediately when available; fresh data arrives via `directory:listing`. */
  getDirectory: (location: RemotePath, forceRefresh = false) =>
    invoke<DirectoryListing>('get_directory', { location, forceRefresh }),
  /** Background revalidation; result arrives via events. */
  refreshDirectory: (location: RemotePath) => invoke<void>('refresh_directory', { location }),

  // --- immediate file operations ------------------------------------------
  createDirectory: (parent: RemotePath, name: string) =>
    invoke<RemotePath>('create_directory', { parent, name }),
  renameEntry: (location: RemotePath, newName: string) =>
    invoke<RemotePath>('rename_entry', { location, newName }),
  /** `confirmed` must be true; the UI asks first. */
  deleteEntries: (locations: RemotePath[], confirmed: boolean) =>
    invoke<DeleteReport>('delete_entries', { locations, confirmed }),

  // --- transfers (upload/download/copy/move/open) --------------------------
  checkConflicts: (request: TransferRequest) => invoke<ConflictInfo[]>('check_conflicts', { request }),
  enqueueTransfer: (request: TransferRequest) => invoke<TransferJob[]>('enqueue_transfer', { request }),
  listTransfers: () => invoke<TransferJob[]>('list_transfers'),
  cancelTransfer: (id: string) => invoke<void>('cancel_transfer', { id }),
  retryTransfer: (id: string) => invoke<TransferJob>('retry_transfer', { id }),
  clearFinishedTransfers: () => invoke<void>('clear_finished_transfers'),
  getTransferHistory: (limit: number) => invoke<TransferHistoryEntry[]>('get_transfer_history', { limit }),
  getSpeedHistory: () => invoke<ThroughputSample[]>('get_speed_history'),
  openRemoteFile: (location: RemotePath, confirmDangerous: boolean) =>
    invoke<OpenFileResult>('open_remote_file', { location, confirmDangerous }),
  getTempUsage: () => invoke<TempUsage>('get_temp_usage'),
  /** `null` = remove all temp downloads not in use. */
  clearTempFiles: (olderThanHours: number | null) =>
    invoke<TempUsage>('clear_temp_files', { olderThanHours }),

  // --- search --------------------------------------------------------------
  searchCache: (query: CacheSearchQuery) => invoke<SearchResult[]>('search_cache', { query }),
  /** Explicit, user-initiated recursive remote search. Results via `search:live`. */
  startLiveSearch: (scope: SearchScope, text: string) => invoke<string>('start_live_search', { scope, text }),
  cancelLiveSearch: (searchId: string) => invoke<void>('cancel_live_search', { searchId }),

  // --- cache management ----------------------------------------------------
  getCacheStats: () => invoke<CacheStats>('get_cache_stats'),
  clearCache: (scope: CacheClearScope) => invoke<void>('clear_cache', { scope }),

  // --- bookmarks -----------------------------------------------------------
  listBookmarks: () => invoke<Bookmark[]>('list_bookmarks'),
  addBookmark: (location: RemotePath, name: string) => invoke<Bookmark>('add_bookmark', { location, name }),
  renameBookmark: (id: number, name: string) => invoke<void>('rename_bookmark', { id, name }),
  removeBookmark: (id: number) => invoke<void>('remove_bookmark', { id }),
  reorderBookmarks: (ids: number[]) => invoke<void>('reorder_bookmarks', { ids }),

  // --- preferences / session -----------------------------------------------
  getPreferences: () => invoke<Preferences>('get_preferences'),
  setPreferences: (prefs: Preferences) => invoke<Preferences>('set_preferences', { prefs }),
  getSession: () => invoke<SessionState>('get_session'),
  saveSession: (session: SessionState) => invoke<void>('save_session', { session }),
} as const

export type Api = typeof api

/** Backend → frontend events. Names match `AppEvent::name()` in Rust. */
export interface EventMap {
  'directory:listing': DirectoryListing
  'directory:status': DirectoryStatus
  'remotes:updated': Remote[]
  'setup:status': SetupStatus
  'transfers:job': TransferJob
  'transfers:stats': ThroughputSample
  'search:live': LiveSearchEvent
}

export function onEvent<K extends keyof EventMap>(
  name: K,
  handler: (payload: EventMap[K]) => void,
): Promise<UnlistenFn> {
  return listen<EventMap[K]>(name, (e) => handler(e.payload))
}
