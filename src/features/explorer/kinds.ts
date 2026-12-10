import {
  File,
  FileArchive,
  FileAudio,
  FileCode,
  FileImage,
  FileSpreadsheet,
  FileText,
  FileVideo,
  Folder,
  type LucideIcon,
} from 'lucide-react'

import type { FileEntry } from '@/types/ipc'

interface Category {
  label: string
  icon: LucideIcon
  exts: string[]
}

const CATEGORIES: Category[] = [
  {
    label: 'Image',
    icon: FileImage,
    exts: ['png', 'jpg', 'jpeg', 'gif', 'webp', 'bmp', 'svg', 'heic', 'tif', 'tiff', 'ico', 'avif'],
  },
  { label: 'Video', icon: FileVideo, exts: ['mp4', 'mkv', 'mov', 'avi', 'webm', 'wmv', 'm4v', 'flv'] },
  { label: 'Audio', icon: FileAudio, exts: ['mp3', 'wav', 'flac', 'aac', 'ogg', 'm4a', 'opus', 'wma'] },
  { label: 'Archive', icon: FileArchive, exts: ['zip', 'tar', 'gz', 'tgz', 'bz2', 'xz', '7z', 'rar', 'zst'] },
  { label: 'Spreadsheet', icon: FileSpreadsheet, exts: ['xls', 'xlsx', 'ods', 'csv', 'tsv'] },
  {
    label: 'Document',
    icon: FileText,
    exts: ['pdf', 'doc', 'docx', 'odt', 'rtf', 'txt', 'md', 'ppt', 'pptx', 'odp', 'epub'],
  },
  {
    label: 'Source Code',
    icon: FileCode,
    exts: [
      'js',
      'ts',
      'tsx',
      'jsx',
      'rs',
      'py',
      'go',
      'java',
      'c',
      'h',
      'cpp',
      'cs',
      'rb',
      'php',
      'sh',
      'json',
      'yaml',
      'yml',
      'toml',
      'html',
      'css',
      'xml',
      'sql',
    ],
  },
]

export function extensionOf(name: string): string {
  const i = name.lastIndexOf('.')
  return i > 0 && i < name.length - 1 ? name.slice(i + 1).toLowerCase() : ''
}

function categoryOf(entry: FileEntry): Category | null {
  const ext = extensionOf(entry.name)
  return CATEGORIES.find((c) => c.exts.includes(ext)) ?? null
}

/** Human-readable kind, e.g. "Folder", "PNG Image", "PDF Document", "File". */
export function kindLabel(entry: FileEntry): string {
  if (entry.isDir) return 'Folder'
  const ext = extensionOf(entry.name)
  const cat = categoryOf(entry)
  if (cat) return `${ext.toUpperCase()} ${cat.label}`
  return ext ? `${ext.toUpperCase()} File` : 'File'
}

export function iconFor(entry: FileEntry): LucideIcon {
  return entry.isDir ? Folder : (categoryOf(entry)?.icon ?? File)
}
