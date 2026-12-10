import { cva, type VariantProps } from 'class-variance-authority'
import * as React from 'react'

import { cn } from '@/lib/utils'

const dot = cva('inline-block size-2 shrink-0 rounded-full', {
  variants: {
    tone: {
      neutral: 'bg-muted-foreground/50',
      success: 'bg-success',
      warning: 'bg-warning',
      danger: 'bg-destructive',
      info: 'bg-primary',
    },
  },
  defaultVariants: { tone: 'neutral' },
})

export interface StatusDotProps extends React.ComponentProps<'span'>, VariantProps<typeof dot> {
  /** Accessible text; the dot is decorative (aria-hidden) when omitted. */
  label?: string
}

/** Coloured status indicator. Colour is never the only signal: pass `label`. */
export function StatusDot({ tone, label, className, ...props }: StatusDotProps) {
  return (
    <span
      role={label ? 'img' : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      className={cn(dot({ tone }), className)}
      {...props}
    />
  )
}
