import { useState } from 'react'
import { createPortal } from 'react-dom'
import { answerReportUrl } from '@shared/answerReport.js'
import { useDialog } from './useDialog.js'

/** The button that reports an answer to Lowerbeam's developer, and the window it opens. */
export function ReportAnswer({ answer, model }: { answer: string; model?: string }): React.JSX.Element {
  const [open, setOpen] = useState(false)
  return (
    <>
      <button type="button" onClick={() => setOpen(true)} title="Report this answer to Lowerbeam's developer" className="hover:text-accent">
        Report
      </button>
      {/* On the page itself: the row of buttons this sits in fades out. */}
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
        aria-labelledby="report-title"
        tabIndex={-1}
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-md rounded-lg border border-edge bg-panel p-4 text-xs text-slate-300"
      >
        <h2 id="report-title" className="text-sm font-semibold text-slate-100">Report this answer</h2>
        <p className="mt-2 leading-relaxed">
          For an answer that is harmful, offensive or otherwise should not have been given. The report is a public
          GitHub issue, so you need an account there. You see it before you post it.
        </p>
        {answer.trim() && (
          <label className="mt-3 flex cursor-pointer items-start gap-2">
            <input type="checkbox" className="mt-0.5" checked={include} onChange={(e) => setInclude(e.target.checked)} />
            <span>
              <span className="block text-slate-100">Include the answer</span>
              <span className="block text-[11px] text-muted">GitHub gets it when the form opens. Leave it out if it holds anything private.</span>
            </span>
          </label>
        )}
        {error && <p role="alert" className="mt-2 text-[11px] text-rose-200">{error}</p>}
        <div className="mt-4 flex justify-end gap-2">
          <button type="button" onClick={onClose} className="rounded border border-edge px-3 py-1 text-muted hover:text-slate-200">
            Cancel
          </button>
          <button type="button" onClick={next} className="rounded bg-accent px-3 py-1 font-medium text-ink">
            Continue on GitHub
          </button>
        </div>
      </div>
    </div>
  )
}
