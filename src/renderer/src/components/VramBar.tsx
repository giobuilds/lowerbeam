import type { VramPlanView } from '@shared/types.js'

const fmt = (n: number): string => n.toLocaleString(undefined, { maximumFractionDigits: 0 })

/**
 * What a start is expected to take of the graphics memory that is free. The
 * numbers come from the GGUF header, and how they were worked out is in the
 * tooltip.
 */
export function VramBar({ plan }: { plan: VramPlanView }): React.JSX.Element {
  const scale = plan.freeMiB ?? plan.totalMiB
  const pct = (v: number): number => (scale > 0 ? Math.min(100, (v / scale) * 100) : 0)
  const over = plan.fits === false
  const parts: [string, string, number][] = [
    ['Weights', 'bg-accent', plan.weightsMiB],
    ['Context', 'bg-violet-400', plan.kvCacheMiB],
    ['Compute', 'bg-amber-400', plan.computeMiB],
    ['Backend', 'bg-slate-500', plan.backendOverheadMiB]
  ]
  return (
    <div className="flex flex-col gap-1.5 px-3.5 py-2.5 text-[13px]" title={plan.notes.join('\n')}>
      <div className="flex gap-3">
        <span className="flex-1 font-medium">Graphics memory, estimated</span>
        <span className={`tabular-nums ${over ? 'text-rose-300' : 'text-muted'}`}>
          {fmt(plan.totalMiB)}{plan.freeMiB !== null && ` of ${fmt(plan.freeMiB)}`} MiB{plan.freeMiB !== null && ' free'}
        </span>
      </div>
      <div aria-hidden="true" className="flex h-2 overflow-hidden rounded-full bg-raised">
        {parts.map(([name, color, mib]) => <div key={name} className={color} style={{ width: `${pct(mib)}%` }} />)}
      </div>
      <p className="flex flex-wrap gap-x-3.5 text-xs text-muted">
        {parts.map(([name, color, mib]) => mib > 0 && (
          <span key={name} className="inline-flex items-center gap-1.5">
            <span aria-hidden="true" className={`size-2 rounded-sm ${color}`} />
            {name} {fmt(mib)}
          </span>
        ))}
      </p>
      {over && (
        <p className="text-xs text-rose-300">
          Too much for this graphics card. Use a shorter context{plan.maxGpuLayers !== null && plan.maxGpuLayers < plan.totalLayers ? `, or ${plan.maxGpuLayers} layers` : ''}.
        </p>
      )}
    </div>
  )
}
