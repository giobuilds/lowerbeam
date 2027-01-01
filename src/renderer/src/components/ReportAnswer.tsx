import { useState } from 'react'
import { createPortal } from 'react-dom'
import { answerReportUrl } from '@shared/answerReport.js'
import { Action } from './MessageActions.js'
import { BUTTON, PRIMARY } from './page.js'
import { useDialog } from './useDialog.js'

/** The button that reports an answer to Lowerbeam's developer, and the window it opens. */
export function ReportAnswer({ answer, model }: { answer: string; model?: string }): React.JSX.Element {
  const [open, setOpen] = useState(false)
  return (
    <>
      <Action icon="flag" label="Report" onClick={() => setOpen(true)} />
      {open && createPortal(<ReportDialog answer={answer} model={model} onClose={() => setOpen(false)} />, document.body)}
    </>
  )
}

function ReportDialog({ answer, model, onClose }: { answer: string; model?: string; onClose: () => void }): React.JSX.Element {
  const panel = useDialog<HTMLDivElement>(onClose)
  const [include, setInclude] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const next = (): void => {
    void (async () => {
      const { version } = await window.llama.app.about()
      await window.llama.reader.openExternal(answerReportUrl({ version, model, answer: include ? answer : undefined }))
      onClose()
    })().catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)))
  }

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-6" onClick={onClose}>
      <div
        ref={panel}
        role="dialog"
        aria-modal="true"
        aria-label="Report this answer"
        tabIndex={-1}
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-md rounded-lg border border-edge bg-panel p-5 text-[13px]"
      >
        <h2 className="text-base font-semibold">Report this answer</h2>
        <p className="mt-2 text-muted">A public post on GitHub, for a harmful or offensive answer.</p>
        {answer.trim() && (
          <label title="GitHub gets it as soon as the form opens" className="mt-4 flex items-center gap-2">
            <input type="checkbox" checked={include} onChange={(e) => setInclude(e.target.checked)} className="size-3.5 accent-accent" />
            Include the answer
          </label>
        )}
        {error && <p role="alert" className="mt-3 text-rose-300">{error}</p>}
        <div className="mt-5 flex justify-end gap-2">
          <button type="button" onClick={onClose} className={BUTTON}>Cancel</button>
          <button type="button" onClick={next} className={PRIMARY}>Continue on GitHub</button>
        </div>
      </div>
    </div>
  )
}
