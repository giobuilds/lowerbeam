import { useEffect, useState } from 'react'

/** The setup shows this too: dismissed there, it stays away in the app. */
let dismissed = false

/** After *Delete all app data* restarted the app: that it is done, or what is still there. */
export function ErasedBanner(): React.JSX.Element | null {
  const [left, setLeft] = useState<string[] | null>(null)
  useEffect(() => {
    void window.llama.data.erased().then((erased) => setLeft(dismissed ? null : (erased?.left ?? null)), () => {})
  }, [])
  const dismiss = (): void => {
    dismissed = true
    setLeft(null)
  }
  return left && <ErasedNotice left={left} onDismiss={dismiss} />
}

export function ErasedNotice({ left, onDismiss }: { left: string[]; onDismiss: () => void }): React.JSX.Element {
  const failed = left.length > 0
  return (
    <div
      role={failed ? 'alert' : 'status'}
      className={`flex items-start gap-3 border-b px-4 py-1.5 text-xs ${failed ? 'border-rose-900 bg-rose-950/40 text-rose-200' : 'border-edge bg-accent/10 text-slate-200'}`}
    >
      {failed ? (
        <div className="min-w-0">
          <p>Some of the app’s data could not be deleted. To finish, delete this yourself:</p>
          <ul className="mt-1 select-text break-all">
            {left.map((path) => <li key={path}>{path}</li>)}
          </ul>
        </div>
      ) : (
        <span>All app data was deleted. Your models and projects were left alone.</span>
      )}
      <button type="button" onClick={onDismiss} className="ml-auto shrink-0 text-[11px] text-muted hover:text-slate-200">
        Dismiss
      </button>
    </div>
  )
}
