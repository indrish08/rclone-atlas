import * as React from 'react'

import { cn } from '@/lib/utils'

/** Plain scrolling container with themed scrollbars (see index.css). Focusable for keyboard scroll. */
export const ScrollArea = React.forwardRef<HTMLDivElement, React.ComponentProps<'div'>>(
  ({ className, tabIndex = 0, ...props }, ref) => (
    <div
      ref={ref}
      tabIndex={tabIndex}
      className={cn('min-h-0 overflow-auto outline-none', className)}
      {...props}
    />
  ),
)
ScrollArea.displayName = 'ScrollArea'
