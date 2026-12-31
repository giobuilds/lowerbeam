import { useEffect, useRef } from 'react'
import { useDictationStore } from '../state/dictationStore.js'

const clock = (seconds: number): string => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`
export const gb = (bytes: number): string => (bytes < 1e9 ? `${Math.floor(bytes / 1e6)} MB` : `${(bytes / 1e9).toFixed(1)} GB`)

const MIC = 'M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM5 11a7 7 0 0 0 14 0M12 18v3'

/** The microphone beside a message box. It is lit for as long as the microphone is on. */
export function DictateButton({ box, disabled }: { box: string; disabled: boolean }): React.JSX.Element {
  const view = useDictationStore((s) => s.view)
  const mine = useDictationStore((s) => s.box === box)
  const elsewhere = useDictationStore((s) => s.box !== null && s.box !== box)
  const asking = useDictationStore((s) => s.asking === box)
  const opening = useDictationStore((s) => s.opening)
  const toggle = useDictationStore((s) => s.toggle)

  const writing = mine && view?.phase === 'writing'
  const on = mine && !writing && view?.phase === 'listening'
  const label = writing ? 'Writing it down' : mine ? 'Stop dictating' : 'Dictate'
  return (
    <button
      type="button"
      aria-label={label}
      aria-pressed={mine}
      aria-expanded={asking || undefined}
      title={mine ? `${label}. Esc stops without writing the rest.` : 'Dictate: talk instead of typing'}
      disabled={(disabled && !mine) || elsewhere || writing || opening}
      onClick={() => void toggle(box)}
      className={`flex shrink-0 items-center gap-1.5 rounded-md border px-2.5 py-2 text-sm disabled:opacity-40 ${
        on ? 'border-rose-500 text-rose-200' : 'border-edge text-muted hover:border-accent hover:text-accent'
      }`}
      style={on ? { boxShadow: `0 0 0 ${(1 + (view?.level ?? 0) * 5).toFixed(1)}px rgb(244 63 94 / 0.25)` } : undefined}
    >
      <svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" className="h-5 w-5">
        <path d={MIC} />
      </svg>
      {on && <span className="text-xs tabular-nums">{clock(view?.seconds ?? 0)}</span>}
      {writing && <span className="text-xs">Writing…</span>}
    </button>
  )
}

/** Above the message box: what dictation needs the first time, and why it could not go on. */
export function DictateNote({ box }: { box: string }): React.JSX.Element | null {
  const view = useDictationStore((s) => s.view)
  const phase = useDictationStore((s) => (s.box === box ? s.view?.phase : undefined))
  const asking = useDictationStore((s) => s.asking === box)
  const error = useDictationStore((s) => s.error)
  const { talk, download, cancelDownload, close } = useDictationStore.getState()
  const first = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (asking) first.current?.focus()
  }, [asking])

  const status = (
    <span role="status" className="sr-only">
      {phase === 'listening' ? 'Listening' : phase === 'writing' ? 'Writing it down' : ''}
    </span>
  )
  if (!asking) {
    return (
      <>
        {status}
        {error && (
          <p role="alert" className="mx-auto max-w-3xl pb-2 text-[11px] text-amber-300">
            {error} <button type="button" onClick={close} className="font-medium underline-offset-2 hover:underline">Dismiss</button>
          </p>
        )}
      </>
    )
  }
  const button = 'rounded-md px-3 py-1.5 text-xs'
  const pct = view ? Math.floor((100 * view.received) / view.size) : 0
  return (
    <div
      ref={first}
      tabIndex={-1}
      role="group"
      aria-label="Dictation"
      onKeyDown={(e) => { if (e.key === 'Escape') close() }}
      className="mx-auto mb-2 max-w-3xl rounded-md border border-edge bg-panel p-3 text-xs outline-none"
    >
      <p className="text-sm font-medium">{view?.ready ? 'Dictation is ready' : 'Talk instead of typing'}</p>
      <p className="mt-1 leading-relaxed text-muted">
        {view?.ready
          ? 'Lowerbeam uses your microphone only while the button is lit. What you say is written into the message box, where you can change it before you send it.'
          : `Lowerbeam writes down what you say, in 30 languages. For that it needs a speech model, ${view?.model ?? ''}: a download of ${gb(view?.size ?? 0)} from Hugging Face, once. Your voice stays on this computer, and no recording is kept.`}
      </p>
      {view?.downloading && (
        <div className="mt-3">
          <div role="progressbar" aria-label="Downloading the speech model" aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct} className="h-1.5 overflow-hidden rounded-full bg-edge">
            <div className="h-full bg-accent transition-all" style={{ width: `${pct}%` }} />
          </div>
          <p className="mt-1 text-muted">{gb(view.received)} of {gb(view.size)}</p>
        </div>
      )}
      {error && <p role="alert" className="mt-2 text-amber-300">{error}</p>}
      <div className="mt-3 flex gap-2">
        {view?.ready ? (
          <button type="button" onClick={() => void talk(box)} className={`${button} bg-accent font-medium text-ink hover:brightness-110`}>Start talking</button>
        ) : view?.downloading ? (
          <button type="button" onClick={cancelDownload} className={`${button} border border-edge hover:border-accent`}>Cancel</button>
        ) : (
          <button type="button" onClick={() => void download()} className={`${button} bg-accent font-medium text-ink hover:brightness-110`}>
            {view && view.received > 0 ? 'Continue the download' : `Download ${gb(view?.size ?? 0)}`}
          </button>
        )}
        <button type="button" onClick={close} className={`${button} text-muted hover:text-accent`}>{view?.downloading ? 'Hide' : 'Not now'}</button>
      </div>
    </div>
  )
}
