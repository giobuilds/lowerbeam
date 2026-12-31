import { useEffect } from 'react'
import { RUNS_ON, testSentence } from '@shared/runsOn.js'
import type { RunsOn } from '@shared/types.js'
import { subscribeToGraphics, useGraphicsStore } from '../state/graphicsStore.js'
import { useServerStore } from '../state/serverStore.js'

/**
 * Integrated graphics or the processor, where the computer has no graphics
 * card of its own. Nothing is shown anywhere else: a card is always faster.
 */
export function GraphicsChoice({ disabled }: { disabled: boolean }): React.JSX.Element | null {
  const { view, step, error } = useGraphicsStore()
  const load = useGraphicsStore((s) => s.load)
  const test = useGraphicsStore((s) => s.test)
  const cancel = useGraphicsStore((s) => s.cancel)
  const use = useGraphicsStore((s) => s.use)
  const path = useServerStore((s) => s.binary?.path)
  const modelPath = useServerStore((s) => s.draft.modelPath)

  useEffect(() => subscribeToGraphics(), [])
  useEffect(() => void load(), [load, path])

  if (!view?.shared) return null
  const testing = step !== null || view.testing
  return (
    <section className="mt-3 rounded-md border border-edge bg-ink/60 p-3 text-[11px]">
      <h3 id="runs-on" className="text-xs font-medium text-muted">Run models on</h3>
      <div role="radiogroup" aria-labelledby="runs-on" className="mt-1.5 flex gap-4 text-xs text-slate-200">
        {(['graphics', 'processor'] as RunsOn[]).map((choice) => (
          <label key={choice} className="flex items-center gap-1.5">
            <input type="radio" name="runs-on" checked={view.uses === choice} disabled={disabled || testing} onChange={() => void use(choice)} />
            {RUNS_ON[choice]}
          </label>
        ))}
      </div>
      <p className="mt-2 leading-snug text-muted">
        {view.test ? testSentence(view.test) : 'These graphics are part of the processor, so either can be the faster one. The test runs the chosen model on both.'}
      </p>
      {error && <p role="alert" className="mt-2 text-rose-300">{error}</p>}
      <div className="mt-2 flex items-center gap-3">
        {testing ? (
          <>
            <span role="status" className="text-muted">Testing the {RUNS_ON[step ?? 'graphics'].toLowerCase()}…</span>
            <button type="button" onClick={() => void cancel()} className="text-accent hover:underline">Cancel</button>
          </>
        ) : (
          <button
            type="button"
            disabled={disabled || !modelPath}
            title={disabled ? 'Stop the server first' : modelPath ? undefined : 'Choose a model first'}
            onClick={() => void test(modelPath)}
            className="rounded border border-edge px-2 py-0.5 hover:border-accent disabled:cursor-not-allowed disabled:opacity-40"
          >
            {view.test ? 'Test again' : 'Test which is faster'}
          </button>
        )}
      </div>
    </section>
  )
}
