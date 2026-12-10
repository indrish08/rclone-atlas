import { Area, AreaChart, ResponsiveContainer, Tooltip as ChartTooltip, XAxis, YAxis } from 'recharts'

import { formatSpeed } from '@/lib/bytes'
import type { ThroughputSample } from '@/types/ipc'

/**
 * Recent throughput. Plots exactly the samples received (linear segments, no
 * smoothing or gap filling), so nothing is interpolated or invented.
 */
export function SpeedGraph({ samples }: { samples: readonly ThroughputSample[] }) {
  if (samples.length === 0) {
    return (
      <div className="flex h-24 items-center justify-center text-xs text-muted-foreground">
        No transfer activity yet
      </div>
    )
  }
  return (
    <div className="h-24 w-full" role="img" aria-label="Recent transfer speed graph">
      <ResponsiveContainer width="100%" height="100%" initialDimension={{ width: 320, height: 96 }}>
        <AreaChart data={samples as ThroughputSample[]} margin={{ top: 4, right: 0, bottom: 0, left: 0 }}>
          <XAxis dataKey="at" type="number" domain={['dataMin', 'dataMax']} hide />
          <YAxis hide domain={[0, 'auto']} />
          <ChartTooltip
            labelFormatter={(at) => new Date(Number(at)).toLocaleTimeString()}
            formatter={(value, name) => [formatSpeed(Number(value)), String(name)]}
            contentStyle={{
              background: 'var(--popover)',
              color: 'var(--popover-foreground)',
              border: '1px solid var(--border)',
              borderRadius: 6,
              fontSize: 12,
            }}
          />
          <Area
            type="linear"
            dataKey="downloadBps"
            name="Download"
            stroke="var(--primary)"
            fill="var(--primary)"
            fillOpacity={0.25}
            strokeWidth={1.5}
            isAnimationActive={false}
            dot={false}
          />
          <Area
            type="linear"
            dataKey="uploadBps"
            name="Upload"
            stroke="var(--success)"
            fill="var(--success)"
            fillOpacity={0.25}
            strokeWidth={1.5}
            isAnimationActive={false}
            dot={false}
          />
        </AreaChart>
      </ResponsiveContainer>
    </div>
  )
}
