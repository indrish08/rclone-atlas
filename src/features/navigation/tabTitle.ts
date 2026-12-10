import { baseName } from '@/lib/paths'
import type { Tab } from '@/stores/tabs'

export function tabTitle(t: Tab): string {
  return t.location ? baseName(t.location) : 'New Tab'
}
