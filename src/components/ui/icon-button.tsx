import * as React from 'react'

import { Button, type ButtonProps } from '@/components/ui/button'
import { Tooltip } from '@/components/ui/tooltip'

export interface IconButtonProps extends Omit<ButtonProps, 'size' | 'children' | 'aria-label'> {
  /** Required: used as aria-label and tooltip text. */
  label: string
  /** Optional shortcut shown in the tooltip, e.g. "Alt+Left". */
  shortcut?: string
  icon: React.ReactNode
  tooltipSide?: 'top' | 'bottom' | 'left' | 'right'
}

/** Square ghost button with an icon, aria-label and tooltip. */
export const IconButton = React.forwardRef<HTMLButtonElement, IconButtonProps>(
  ({ label, shortcut, icon, tooltipSide, variant = 'ghost', ...props }, ref) => (
    <Tooltip label={shortcut ? `${label} (${shortcut})` : label} side={tooltipSide}>
      <Button ref={ref} variant={variant} size="icon" aria-label={label} {...props}>
        {icon}
      </Button>
    </Tooltip>
  ),
)
IconButton.displayName = 'IconButton'
