import type { ModelEntryView, ServerPhase } from '@shared/types.js'
import { fileName } from '@shared/paths.js'
import { modelIdOf, servedModel } from '@shared/served.js'
import { useChatStore } from '../state/chatStore.js'
import { useCodingStore } from '../state/codingStore.js'
import { chatModels, useServerStore } from '../state/serverStore.js'
import { Icon } from './Icon.js'
import { Popover } from './Popover.js'

export const ITEM = 'flex w-full items-center gap-2 rounded-md px-2.5 py-1.5 text-left text-[13px] text-text hover:bg-hover focus-visible:bg-hover disabled:opacity-40 disabled:hover:bg-transparent'
const size = (bytes: number): string => (bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.round(bytes / 1e6)} MB`)

/** Two files can hold one model. Then its quant tells them apart. */
const called = (model: ModelEntryView, all: ModelEntryView[]): string => {
  const name = model.name || modelIdOf(model.path)
  return all.filter((other) => (other.name || modelIdOf(other.path)) === name).length > 1 ? `${name} ${model.quant ?? fileName(model.path)}` : name
}

/** The model that answers, in the message box. Picking another one starts it in its place. */
export function ModelChip({ onModels }: { onModels: () => void }): React.JSX.Element {
  const status = useServerStore((s) => s.status)
  const activeModel = useServerStore((s) => s.activeModel)
  const phase: ServerPhase = status?.phase ?? 'stopped'
  const router = status?.router ?? null
  // Worked out here: it is a new object each time, and as a selector that would never settle.
  const running = servedModel(status, activeModel)
  const library = useServerStore((s) => s.models)
  const chosen = useServerStore((s) => s.draft.modelPath)
  const busy = useServerStore((s) => s.busy)
  const { runModel, setActiveModel, stop } = useServerStore.getState()
  // What is being written would be cut off.
  const chatting = useChatStore((s) => Object.keys(s.streams).length > 0)
  const working = useCodingStore((s) => s.starting || s.measure?.state === 'running' || s.runs.some((run) => run.outcome === 'running'))
  const inUse = chatting || working

  const models = chatModels(library)
  const nameOf = (path: string): string => {
    const known = models.find((model) => model.path === path)
    return known ? called(known, models) : modelIdOf(path)
  }
  const starting = phase === 'starting' || phase === 'loading' || (busy && phase === 'stopped' && Boolean(chosen))
  const up = phase === 'ready' || phase === 'degraded'
  const shown = router && !starting ? running?.id : up ? running && nameOf(running.modelPath) : starting ? nameOf(running?.modelPath ?? chosen) : null
  const says = starting ? `Loading ${shown}` : phase === 'stopping' ? 'Stopping…' : (shown ?? 'Choose a model')

  const rows = router && up
    ? router.models.filter((model) => !model.embed).map((model) => ({
        key: model.id, name: model.id, on: model.state === 'loaded', current: model.id === running?.id, off: false,
        hint: model.state === 'failed' ? 'Failed' : model.state === 'loading' ? 'Loading' : '', pick: () => setActiveModel(model.id)
      }))
    : models.map((model) => {
        const current = up && model.path === running?.modelPath
        return {
          key: model.path, name: called(model, models), on: current, current, off: !current && (inUse || busy || phase === 'stopping'),
          hint: size(model.fileSize), pick: () => { if (!current) void runModel(model.path) }
        }
      })

  return (
    <Popover
      kind="menu"
      label={`Model: ${says}`}
      title={up && running?.modalities?.vision ? `${says}\nReads images` : says}
      buttonClass={`flex h-8 min-w-0 max-w-full items-center gap-1.5 rounded-md px-2 text-[13px] hover:bg-hover ${shown || phase === 'stopping' ? 'text-text' : 'font-semibold text-accent'}`}
      className="max-h-[min(20rem,45vh)] w-72 overflow-y-auto p-1"
      button={
        <>
          {starting || phase === 'stopping'
            ? <span aria-hidden="true" className="size-3 shrink-0 animate-spin rounded-full border-2 border-field border-t-accent" />
            : shown && <span aria-hidden="true" className={`size-2 shrink-0 rounded-full ${phase === 'degraded' ? 'bg-orange-400' : 'bg-emerald-400'}`} />}
          <span role="status" className="max-w-48 truncate">{says}</span>
          <Icon name="open" className="size-3.5 text-muted" />
        </>
      }
    >
      {(close) => (
        <>
          {rows.map((row) => (
            <button
              key={row.key}
              type="button"
              role="menuitemradio"
              aria-checked={row.current}
              disabled={row.off}
              title={row.off && inUse ? 'Wait for the answer first' : row.name}
              onClick={() => { close(); row.pick() }}
              className={ITEM}
            >
              <span aria-hidden="true" className={`size-2 shrink-0 rounded-full ${row.on ? 'bg-emerald-400' : 'bg-field'}`} />
              <span className="min-w-0 flex-1 truncate">{row.name}</span>
              <span className="shrink-0 text-xs text-muted">{row.hint}</span>
              {row.current && <Icon name="check" className="size-4 text-accent" />}
            </button>
          ))}
          {rows.length > 0 && <div className="mx-1 my-1 h-px bg-edge" />}
          {(up || phase === 'starting' || phase === 'loading') && (
            <button type="button" role="menuitem" disabled={busy} onClick={() => { close(); void stop() }} className={ITEM}>
              <Icon name="stop" className="size-4 fill-current text-muted" />
              Stop the model
            </button>
          )}
          <button type="button" role="menuitem" onClick={() => { close(); onModels() }} className={ITEM}>
            <Icon name="models" className="size-4 text-muted" />
            {rows.length > 0 ? 'Manage models' : 'Get a model'}
          </button>
        </>
      )}
    </Popover>
  )
}

/** Above the message box: that a model could not be started, or stopped by itself. */
export function ModelTrouble({ onServer }: { onServer: () => void }): React.JSX.Element | null {
  const crashed = useServerStore((s) => s.status?.phase === 'crashed')
  const error = useServerStore((s) => s.error)
  const clearError = useServerStore((s) => s.clearError)
  if (!crashed && !error) return null
  const link = 'font-medium underline-offset-2 hover:underline'
  return (
    <p role="alert" className="mx-auto max-w-3xl pb-2 text-xs text-rose-300">
      {error ?? 'The model stopped by itself.'}{' '}
      {error ? <button type="button" onClick={clearError} className={link}>Dismiss</button> : <button type="button" onClick={onServer} className={link}>See why</button>}
    </p>
  )
}
