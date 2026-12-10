import { ArrowUpDownIcon } from 'lucide-react'

import { Button } from '@/components/ui/button'
import { Tooltip } from '@/components/ui/tooltip'
import { useTransfers } from '@/hooks/useTransfers'
import { overallProgress } from '@/features/transfers/progress'
import { useUiStore } from '@/stores/ui'

const R = 7
const C = 2 * Math.PI * R

export function TransfersButton() {
  const { activeJobs } = useTransfers()
  const open = useUiStore((s) => s.transfersOpen)
  const setOpen = useUiStore((s) => s.setTransfersOpen)
  const count = activeJobs.length
  const progress = overallProgress(activeJobs)

  return (
    <Tooltip label={count > 0 ? `Transfers (${count} active)` : 'Transfers'}>
      <Button
        variant="ghost"
        size="icon"
        aria-label={count > 0 ? `Transfers, ${count} active` : 'Transfers'}
        aria-pressed={open}
        onClick={() => setOpen(!open)}
        className="relative"
      >
        {progress !== null ? (
          <svg
            viewBox="0 0 20 20"
            className="size-5"
            role="img"
            aria-label={`${Math.round(progress * 100)}% complete`}
          >
            <circle cx="10" cy="10" r={R} fill="none" strokeWidth="2" className="stroke-muted" />
            <circle
              cx="10"
              cy="10"
              r={R}
              fill="none"
              strokeWidth="2"
              strokeLinecap="round"
              className="stroke-primary"
              strokeDasharray={C}
              strokeDashoffset={C * (1 - progress)}
              transform="rotate(-90 10 10)"
            />
          </svg>
        ) : (
          <ArrowUpDownIcon />
        )}
        {count > 0 && (
          <span className="absolute -top-0.5 -right-0.5 flex min-w-4 items-center justify-center rounded-full bg-primary px-1 text-[10px] leading-4 text-primary-foreground">
            {count}
          </span>
        )}
      </Button>
    </Tooltip>
  )
}
