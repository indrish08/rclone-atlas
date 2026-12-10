import { QueryClientProvider } from '@tanstack/react-query'
import { useState } from 'react'

import { createQueryClient } from '@/app/queryClient'
import { AppShell } from '@/app/AppShell'
import { TooltipProvider } from '@/components/ui/tooltip'
import { SetupScreen } from '@/features/setup/SetupScreen'
import { useApplyReduceTransparency, useApplyTheme } from '@/hooks/useTheme'
import { usePreferences } from '@/hooks/usePreferences'
import { useSetupStatus } from '@/hooks/useSetupStatus'
import { useUiStore } from '@/stores/ui'

function Root() {
  const { preferences } = usePreferences()
  const reduceTransparency = useUiStore((s) => s.reduceTransparency)
  useApplyTheme(preferences?.theme)
  useApplyReduceTransparency(reduceTransparency)

  const { status, isLoading, error } = useSetupStatus()
  if (status?.phase === 'ready') return <AppShell />
  return <SetupScreen status={status} loading={isLoading} queryError={error} />
}

export function App() {
  const [client] = useState(createQueryClient)
  return (
    <QueryClientProvider client={client}>
      <TooltipProvider delayDuration={500}>
        <Root />
      </TooltipProvider>
    </QueryClientProvider>
  )
}
