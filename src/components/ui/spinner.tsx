import { Loader2Icon } from 'lucide-react'

import { cn } from '@/lib/utils'

/** Small inline spinner. `label` is announced to assistive tech. */
export function Spinner({ className, label = 'Loading' }: { className?: string; label?: string }) {
  return (
    <span role="status" aria-label={label} className="inline-flex">
      <Loader2Icon aria-hidden className={cn('size-4 animate-spin text-muted-foreground', className)} />
    </span>
  )
}
