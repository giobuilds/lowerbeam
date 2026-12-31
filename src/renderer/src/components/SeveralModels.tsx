import { useServerStore } from '../state/serverStore.js'
import { modelTitle } from './modelTitle.js'
import { BUTTON, INPUT, PRIMARY, ROWS, Section } from './page.js'
import { useAnswering } from './UseModel.js'

/**
 * Several models behind llama-server's router: which it may load, and how
 * many at once. Each runs with the settings it last started with on its own,
 * or the defaults; the plan is the worst case of the largest ones resident
 * together, each in its own process.
 */
export function SeveralModels(): React.JSX.Element {
  const models = useServerStore((s) => s.models)
  const chosen = useServerStore((s) => s.routerDraft)
  const plan = useServerStore((s) => s.routerPlan)
  const status = useServerStore((s) => s.status)
  const busy = useServerStore((s) => s.busy)
  const { toggleRouterModel, toggleEmbed, setRouterMax, setLaunchMode, start, stop } = useServerStore.getState()
  const answering = useAnswering()
  const running = Boolean(status?.router) && status?.phase !== 'stopped' && status?.phase !== 'crashed'
  const usable = models.filter((m) => !m.error && !m.isProjector)
  const gb = (mib: number): string => `${(mib / 1024).toFixed(1)} GB`

  const run = async (): Promise<void> => {
    if (status?.pid) {
      await stop()
      if (useServerStore.getState().error) return
    }
    setLaunchMode('router')
    await start()
  }
  return (
    <Section
      title="Several models at once"
      aside={
        running
          ? <button type="button" disabled={busy || answering} onClick={() => void stop()} className={BUTTON}>Stop</button>
          : <button type="button" disabled={busy || answering || chosen.models.length === 0} onClick={() => void run()} className={PRIMARY}>Start</button>
      }
    >
      <div className={ROWS}>
        {usable.length === 0 && <p className="px-3.5 py-3 text-[13px] text-muted">No models yet.</p>}
        {usable.map((m) => {
          const planned = plan?.models.find((p) => p.modelPath === m.path)
          const on = chosen.models.includes(m.path)
          const embeds = chosen.embed.includes(m.path)
          return (
            <div key={m.path} className="flex min-h-10 items-center gap-3 px-3.5 py-1 text-[13px]" title={m.path}>
              <label className="flex min-w-0 flex-1 items-center gap-2.5">
                <input type="checkbox" disabled={running} checked={on} onChange={() => toggleRouterModel(m.path)} className="accent-accent" />
                <span className="truncate">{modelTitle(m, usable)}</span>
              </label>
              {on && (
                <label className="flex shrink-0 items-center gap-1.5 text-xs text-muted" title="For other programs that search text by meaning. It runs on the processor, and does not chat.">
                  <input type="checkbox" disabled={running} checked={embeds} onChange={() => toggleEmbed(m.path)} className="accent-accent" />
                  Embeddings only
                </label>
              )}
              {planned && <span className={`shrink-0 text-xs ${planned.error ? 'text-rose-300' : 'text-muted'}`}>{planned.error ?? (embeds ? 'Processor' : gb(planned.totalMiB))}</span>}
            </div>
          )
        })}
        {chosen.models.length > 1 && (
          <label className="flex min-h-11 items-center gap-3 px-3.5 py-1.5 text-[13px]" title="Past this, the one that was used longest ago makes room.">
            <span className="flex-1 font-medium">In memory together</span>
            {plan && (
              <span className={`text-xs ${plan.fits === false ? 'text-rose-300' : 'text-muted'}`} title={plan.worstCase.join(', ')}>
                {gb(plan.worstCaseMiB)}{plan.freeMiB !== null ? ` of ${gb(plan.freeMiB)} free` : ''}{plan.fits === false ? ': too much' : ''}
              </span>
            )}
            <input type="number" min={1} max={chosen.models.length} value={chosen.modelsMax} disabled={running} onChange={(e) => setRouterMax(Number(e.target.value))} className={`${INPUT} w-16`} />
          </label>
        )}
      </div>
    </Section>
  )
}
