import { AlertTriangleIcon } from 'lucide-react'

import { Button } from '@/components/ui/button'
import type { ErrorDto } from '@/types/ipc'

import { EmptyState } from './empty-state'

export interface ErrorStateProps {
  error: ErrorDto
  title?: string
  /** Shown only when provided and (by default) when the error is retryable. */
  onRetry?: () => void
  /** Show Retry even for non-retryable errors (user-initiated re-check). */
  alwaysRetry?: boolean
  className?: string
}

/** Error message with an optional Retry. The message is plain text (never HTML). */
export function ErrorState({
  error,
  title = 'Something went wrong',
  onRetry,
  alwaysRetry,
  className,
}: ErrorStateProps) {
  const canRetry = !!onRetry && (alwaysRetry || error.retryable)
  return (
    <EmptyState
      role="alert"
      className={className}
      icon={<AlertTriangleIcon />}
      title={title}
      description={<span className="select-text break-words">{error.message}</span>}
      action={
        canRetry ? (
          <Button variant="outline" onClick={onRetry}>
            Retry
          </Button>
        ) : undefined
      }
    />
  )
}
