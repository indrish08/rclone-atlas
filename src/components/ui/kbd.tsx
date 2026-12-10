import * as React from 'react'

import { cn } from '@/lib/utils'

/** Keyboard shortcut hint: `<Kbd>Ctrl+F</Kbd>`. */
export function Kbd({ className, ...props }: React.ComponentProps<'kbd'>) {
  return (
    <kbd
      className={cn(
        'inline-flex h-4.5 min-w-4.5 items-center justify-center rounded-sm border border-border bg-muted px-1 font-sans text-[11px] leading-none text-muted-foreground',
        className,
      )}
      {...props}
    />
  )
}
