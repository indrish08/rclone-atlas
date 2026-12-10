/** Why a name is unusable, or null. The backend validates again. */
export function nameProblem(name: string): string | null {
  const n = name.trim()
  if (!n) return 'Enter a name.'
  if (n === '.' || n === '..') return 'That name is not allowed.'
  if (n.includes('/')) return 'Names cannot contain “/”.'
  return null
}

export function deleteWarning(usesTrash: boolean | null | undefined): string {
  if (usesTrash === true) return "Items will be moved to the provider's trash."
  if (usesTrash === false) return 'Items will be permanently deleted. This cannot be undone.'
  return 'Items may be permanently deleted. This cannot be undone.'
}
