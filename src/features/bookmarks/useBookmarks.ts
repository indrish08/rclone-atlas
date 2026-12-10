import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { api } from '@/lib/ipc'
import type { Bookmark } from '@/types/ipc'

export const BOOKMARKS_KEY = ['bookmarks'] as const

/** Move one id within an ordered list. Out-of-range indices clamp. */
export function moveItem<T>(items: readonly T[], from: number, to: number): T[] {
  if (from < 0 || from >= items.length) return items.slice()
  const target = Math.max(0, Math.min(items.length - 1, to))
  const next = items.slice()
  const [item] = next.splice(from, 1)
  next.splice(target, 0, item!)
  return next
}

export function useBookmarks() {
  const client = useQueryClient()
  const query = useQuery({
    queryKey: BOOKMARKS_KEY,
    queryFn: api.listBookmarks,
    select: (list: Bookmark[]) => [...list].sort((a, b) => a.position - b.position || a.id - b.id),
  })
  const invalidate = () => client.invalidateQueries({ queryKey: BOOKMARKS_KEY })

  const rename = useMutation({
    mutationFn: ({ id, name }: { id: number; name: string }) => api.renameBookmark(id, name),
    onSettled: invalidate,
  })
  const remove = useMutation({ mutationFn: (id: number) => api.removeBookmark(id), onSettled: invalidate })
  const reorder = useMutation({
    mutationFn: (ids: number[]) => api.reorderBookmarks(ids),
    onMutate: async (ids) => {
      await client.cancelQueries({ queryKey: BOOKMARKS_KEY })
      client.setQueryData<Bookmark[]>(BOOKMARKS_KEY, (list) =>
        list?.map((b) => ({ ...b, position: ids.indexOf(b.id) })),
      )
    },
    onSettled: invalidate,
  })
  return { query, rename, remove, reorder }
}
