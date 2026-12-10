import { open } from '@tauri-apps/plugin-dialog'

const isWindows = () => typeof navigator !== 'undefined' && /windows/i.test(navigator.userAgent)

/** Native file picker for the rclone executable. Returns null if cancelled. */
export async function pickRcloneExecutable(): Promise<string | null> {
  const picked = await open({
    multiple: false,
    directory: false,
    title: 'Choose rclone executable',
    // Executables have no extension on macOS/Linux, so only filter on Windows.
    filters: isWindows() ? [{ name: 'rclone', extensions: ['exe'] }] : undefined,
  })
  return typeof picked === 'string' ? picked : null
}

/** Native file picker for rclone.conf. Returns null if cancelled. */
export async function pickConfigFile(): Promise<string | null> {
  const picked = await open({
    multiple: false,
    directory: false,
    title: 'Choose rclone config file',
    filters: [
      { name: 'rclone config', extensions: ['conf'] },
      { name: 'All files', extensions: ['*'] },
    ],
  })
  return typeof picked === 'string' ? picked : null
}

/** Native folder picker. Returns null if cancelled. */
export async function pickDirectory(title: string): Promise<string | null> {
  const picked = await open({ multiple: false, directory: true, title })
  return typeof picked === 'string' ? picked : null
}
