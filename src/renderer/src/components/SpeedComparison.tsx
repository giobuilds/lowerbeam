import { useEffect, useState } from 'react'
import { PRESETS, fastest, useBenchStore } from '../state/benchStore.js'
import { useServerStore } from '../state/serverStore.js'
import type { BenchResult, MachineProfileView } from '@shared/types.js'
import { BUTTON, INPUT, PRIMARY, Problem } from './page.js'

const ts = (n: number): string => n.toLocaleString(undefined, { maximumFractionDigits: 1 })
const gbs = (b: number | null): string => (b === null ? 'not measured' : `${(b / 1e9).toFixed(0)} GB/s`)

/**
 * Measures launch settings against each other, so that they are chosen by
 * measurements rather than folklore. Sampler settings are not here on
 * purpose: they do not change speed, so there would be nothing to measure.
 */
export function SpeedComparison({ path }: { path: string }): React.JSX.Element {
  const { run: last, selectedPresets, nPrompt, nGen, repetitions, error } = useBenchStore()
  const { init, togglePreset, setSizes, start, cancel, applyBest, clearError } = useBenchStore.getState()
  const serverRunning = useServerStore((s) => Boolean(s.status?.pid))
  const [machine, setMachine] = useState<MachineProfileView | null>(null)
  const [used, setUsed] = useState<BenchResult | null>(null)

  useEffect(() => void init(), [init])
  // A finished run adds measurements, so what is known of the computer is read again.
  useEffect(() => {
    if (last?.state !== 'running') void window.llama.machine.profile().then(setMachine).catch(() => {})
  }, [last?.state])

  const running = last?.state === 'running'
  const run = last?.request.modelPath === path ? last : null
  const size = (label: string, value: number, change: (n: number) => void): React.JSX.Element => (
    <label className="flex items-center gap-2 text-[13px]">
      {label}
      <input type="number" min={1} value={value} disabled={running} onChange={(e) => change(Number(e.target.value))} className={`${INPUT} w-18`} />
    </label>
  )
  const table = (kind: BenchResult['kind'], title: string, hint: string): React.JSX.Element | null => {
    const rows = run ? run.results.filter((r) => r.kind === kind) : []
    if (!run || rows.length === 0) return null
    return <Results title={title} hint={hint} rows={rows} best={fastest(run.results, kind)} used={used} onUse={(r) => { applyBest(r); setUsed(r) }} />
  }

  return (
    <div className="flex flex-col gap-4">
      {error && <Problem onDismiss={clearError}>{error}</Problem>}
      {run?.state === 'failed' && <Problem>{run.error}</Problem>}
      <div className="grid gap-x-6 gap-y-1.5 sm:grid-cols-2">
        {PRESETS.map((p) => (
          <label key={p.id} className="flex items-center gap-2 text-[13px]" title={p.description}>
            <input type="checkbox" checked={selectedPresets.includes(p.id)} disabled={running} onChange={() => togglePreset(p.id)} className="accent-accent" />
            {p.label}
            {p.id === 'calibrate' && machine && (
              <span className={`truncate text-xs ${machine.cpuAssumed ? 'text-amber-200' : 'text-muted'}`} title="How fast each reads its memory. The speeds shown before a download come from this.">
                {machine.cpuAssumed ? 'not done yet' : `${gbs(machine.gpuBytesPerSecond)}, processor ${gbs(machine.cpuBytesPerSecond)}`}
              </span>
            )}
          </label>
        ))}
      </div>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        {size('Tokens to read', nPrompt, (v) => setSizes({ nPrompt: v }))}
        {size('to write', nGen, (v) => setSizes({ nGen: v }))}
        {size('Repeats', repetitions, (v) => setSizes({ repetitions: v }))}
        <span className="flex-1" />
        {serverRunning && !running && <span className="text-xs text-amber-200">Stop the model first, for true numbers.</span>}
        {running
          ? <button type="button" onClick={() => void cancel()} className={BUTTON}>Cancel</button>
          : <button type="button" onClick={() => void start()} disabled={selectedPresets.length === 0} className={PRIMARY}>Compare</button>}
      </div>
      {running && last?.progress && (
        <div>
          <div role="progressbar" aria-label="Comparing" aria-valuemin={0} aria-valuemax={last.progress.total} aria-valuenow={last.progress.current} className="h-1.5 overflow-hidden rounded-full bg-raised">
            <div className="h-full rounded-full bg-accent transition-all" style={{ width: `${(last.progress.current / Math.max(1, last.progress.total)) * 100}%` }} />
          </div>
          <p className="mt-1 text-xs text-muted">{last.progress.current} of {last.progress.total} · {last.progress.stage}</p>
        </div>
      )}
      {table('generation', 'Writing', 'What you wait for in an answer')}
      {table('prompt', 'Reading', 'How fast a long chat is read again')}
    </div>
  )
}

function Results({ title, hint, rows, best, used, onUse }: {
  title: string
  hint: string
  rows: BenchResult[]
  best: BenchResult | null
  used: BenchResult | null
  onUse: (r: BenchResult) => void
}): React.JSX.Element {
  const sorted = [...rows].sort((a, b) => b.tokensPerSecond - a.tokensPerSecond)
  const top = sorted[0]!.tokensPerSecond
  return (
    <table className="w-full text-[13px]">
      <thead className="text-xs text-muted">
        <tr>
          <th title={hint} className="py-1 text-left font-semibold">{title}</th>
          <th className="py-1 text-right font-medium">Tokens a second</th>
          <th className="w-20" />
          <th className="w-20" />
        </tr>
      </thead>
      <tbody>
        {sorted.map((r, i) => {
          const behind = ((r.tokensPerSecond - top) / top) * 100
          return (
            <tr key={i} className="border-t border-edge" title={`${r.backend}, build ${r.buildCommit}`}>
              <td className="py-1.5">{describe(r)}</td>
              <td className="py-1.5 text-right tabular-nums">{ts(r.tokensPerSecond)}{r.stddev > 0 && <span className="text-muted"> ±{ts(r.stddev)}</span>}</td>
              <td className={`py-1.5 text-right text-xs tabular-nums ${r === best ? 'text-emerald-300' : 'text-muted'}`}>{behind === 0 ? 'Best' : `${behind.toFixed(1)}%`}</td>
              <td className="py-1.5 text-right">{r === used ? <span className="text-xs text-muted">Used</span> : <button type="button" onClick={() => onUse(r)} className={BUTTON}>Use</button>}</td>
            </tr>
          )
        })}
      </tbody>
    </table>
  )
}

/** Only the settings that varied are named; the rest would be noise in the row. */
function describe(r: BenchResult): string {
  const parts: string[] = [`Flash attention ${r.flashAttn}`]
  if (r.cacheTypeK !== 'f16' || r.cacheTypeV !== 'f16') {
    parts.push(r.cacheTypeK === r.cacheTypeV ? `KV cache ${r.cacheTypeK}` : `KV cache ${r.cacheTypeK}/${r.cacheTypeV}`)
  }
  if (r.gpuLayers >= 0) parts.push(r.gpuLayers === 999 ? 'all layers' : `${r.gpuLayers} layers`)
  if (r.ubatch) parts.push(`batch ${r.ubatch}`)
  parts.push(`${r.threads} threads`)
  return parts.join(', ')
}
