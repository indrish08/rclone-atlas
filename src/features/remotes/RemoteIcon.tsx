import { CloudIcon, DatabaseIcon, HardDriveIcon, LayersIcon, LockIcon, ServerIcon } from 'lucide-react'

import { cn } from '@/lib/utils'

const SERVER = new Set(['sftp', 'ftp', 'ftps', 'webdav', 'smb', 'http', 'hdfs', 'ssh'])
const OBJECT = new Set([
  's3',
  'b2',
  'gcs',
  'google cloud storage',
  'azureblob',
  'azurefiles',
  'swift',
  'qingstor',
  'oos',
  'storj',
])
const VIRTUAL = new Set(['alias', 'union', 'combine', 'chunker', 'cache', 'hasher', 'compress'])

/** Provider icon chosen by rclone backend type (generic cloud when unknown). */
export function RemoteIcon({ backendType, className }: { backendType: string | null; className?: string }) {
  const t = backendType?.toLowerCase() ?? ''
  const Icon =
    t === 'local'
      ? HardDriveIcon
      : t === 'crypt'
        ? LockIcon
        : SERVER.has(t)
          ? ServerIcon
          : OBJECT.has(t)
            ? DatabaseIcon
            : VIRTUAL.has(t)
              ? LayersIcon
              : CloudIcon
  return <Icon aria-hidden className={cn('size-4 shrink-0 text-muted-foreground', className)} />
}
