import { useEffect } from 'react'
import { RUNS_ON, testSentence } from '@shared/runsOn.js'
import type { RunsOn } from '@shared/types.js'
import { subscribeToGraphics, useGraphicsStore } from '../state/graphicsStore.js'
import { chatModels, useServerStore } from '../state/serverStore.js'
import { BUTTON, Row } from './page.js'

/**
 * Integrated graphics or the processor, where the computer has no graphics
 * card of its own. Nothing is shown anywhere else: a card is always faster.
 */
export function GraphicsChoice({ disabled }: { disabled: boolean }): React.JSX.Element | null {
  const { view, step, error } = useGraphicsStore()
  const { load, test, cancel, use } = useGraphicsStore.getState()
  const path = useServerStore((s) => s.binary?.path)
  // The model last chosen is the one to try it with.
  const modelPath = useServerStore((s) => s.draft.modelPath || chatModels(s.models)[0]?.path)

  useEffect(() => subscribeToGraphics(), [])
  useEffect(() => void load(), [load, path])

  if (!view?.shared) return null
  const testing = step !== null || view.testing
  return (
    <Row
      label="Run models on"
      hint={
        error ? <span role="alert" className="text-rose-300">{error}</span>
          : testing ? <span role="status">Testing the {RUNS_ON[step ?? 'graphics'].toLowerCase()}…</span>
            : view.test ? testSentence(view.test) : null
      }
    >
      <select aria-label="Run models on" value={view.uses} disabled={disabled || testing} onChange={(e) => void use(e.target.value as RunsOn)} className="h-8 rounded-md border border-field bg-ink px-2 text-[13px] outline-none focus:border-accent disabled:opacity-50">
        {(['graphics', 'processor'] as RunsOn[]).map((choice) => <option key={choice} value={choice}>{RUNS_ON[choice]}</option>)}
      </select>
      {testing
        ? <button type="button" onClick={() => void cancel()} className={BUTTON}>Cancel</button>
        : (
          <button type="button" disabled={disabled || !modelPath} title={disabled ? 'Stop the model first' : modelPath ? 'Finds out which is faster' : 'Get a model first'} onClick={() => modelPath && void test(modelPath)} className={BUTTON}>
            {view.test ? 'Test again' : 'Test'}
          </button>
        )}
    </Row>
  )
}
