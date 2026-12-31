import { servedModels } from '@shared/served.js'
import { useChatStore } from '../state/chatStore.js'
import { useCodingStore } from '../state/codingStore.js'
import { useServerStore } from '../state/serverStore.js'
import { BUTTON, TAG } from './page.js'

/** Whether an answer is being written, which starting or stopping a model would cut off. */
export function useAnswering(): boolean {
  const chatting = useChatStore((s) => Object.keys(s.streams).length > 0)
  const working = useCodingStore((s) => s.starting || s.measure?.state === 'running' || s.runs.some((run) => run.outcome === 'running'))
  return chatting || working
}

/** What the server is doing with this file, or null. */
export function useServed(path: string): 'loaded' | 'loading' | 'waiting' | null {
  const status = useServerStore((s) => s.status)
  const starting = useServerStore((s) => s.busy && s.launchMode === 'single' && s.draft.modelPath === path && !s.status?.pid)
  const model = servedModels(status).find((one) => one.modelPath === path)
  if (!model) return starting ? 'loading' : null
  return model.state === 'loaded' || model.state === 'loading' ? model.state : 'waiting'
}

/** Starts this model in place of the one that runs, or stops it. */
export function UseModel({ path }: { path: string }): React.JSX.Element {
  const served = useServed(path)
  const stage = useServerStore((s) => s.status?.loadStage)
  const busy = useServerStore((s) => s.busy)
  const { runModel, stop } = useServerStore.getState()
  const answering = useAnswering()
  const why = answering ? 'Wait for the answer first' : undefined

  if (!served) return <button type="button" disabled={busy || answering} title={why} onClick={() => void runModel(path)} className={BUTTON}>Use</button>
  return (
    <>
      {served !== 'waiting' && (
        <span role="status" title={stage ?? undefined} className={TAG}>
          <span aria-hidden="true" className={`size-1.5 rounded-full ${served === 'loaded' ? 'bg-emerald-400' : 'animate-pulse bg-amber-400'}`} />
          {served === 'loaded' ? 'Loaded' : 'Loading'}
        </span>
      )}
      <button type="button" disabled={(busy && served === 'loaded') || answering} title={why} onClick={() => void stop()} className={BUTTON}>Stop</button>
    </>
  )
}
