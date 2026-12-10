import * as React from 'react'

import { cn } from '@/lib/utils'

export interface EmptyStateProps extends Omit<React.ComponentProps<'div'>, 'title'> {
  icon?: React.ReactNode
  title: React.ReactNode
  description?: React.ReactNode
  /** Buttons or other actions rendered below the text. */
  action?: React.ReactNode
}

/** Centered, quiet placeholder for "nothing here" states. */
export function EmptyState({ icon, title, description, action, className, ...props }: EmptyStateProps) {
  return (
    <div
      className={cn(
        'flex h-full min-h-32 flex-col items-center justify-center gap-1.5 p-6 text-center',
        className,
      )}
      {...props}
    >
      {icon && (
        <div aria-hidden className="mb-1 text-muted-foreground [&_svg]:size-8 [&_svg]:stroke-1">
          {icon}
        </div>
      )}
      <p className="text-[13px] font-medium">{title}</p>
      {description && <p className="max-w-sm text-xs text-muted-foreground">{description}</p>}
      {action && <div className="mt-2 flex gap-2">{action}</div>}
    </div>
  )
}
