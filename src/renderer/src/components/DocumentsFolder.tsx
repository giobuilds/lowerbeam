import { useDocumentsStore } from '../state/documentsStore.js'

const count = (some: number, one: string): string => `${some.toLocaleString('en-US')} ${one}${some === 1 ? '' : 's'}`

/** The folder that Search documents looks in: choosing it, and what was found there. */
export function DocumentsFolder(): React.JSX.Element {
  const view = useDocumentsStore((s) => s.view)
  const error = useDocumentsStore((s) => s.error)
  const { choose, forget } = useDocumentsStore.getState()
  const button = 'shrink-0 rounded border border-edge px-2 py-0.5 text-[11px] text-muted hover:text-slate-200'
  const problems = view?.problems ?? []
  return (
    <div>
      <div className="flex items-center gap-2">
        <div className="min-w-0 flex-1">
          <p className="text-xs text-slate-200">Search documents</p>
          <p className="text-[11px] text-muted">Finds passages in a folder you choose, and says where they stand. PDF, Word, LibreOffice, text, Markdown and web pages.</p>
        </div>
        <button type="button" onClick={() => void choose()} className={button}>{view?.folder ? 'Change folder' : 'Choose folder'}</button>
        {view?.folder && <button type="button" onClick={() => void forget()} className={button}>Stop using it</button>}
      </div>
      {view?.folder && (
        <div className="mt-1.5 rounded bg-ink/60 px-2 py-1.5 text-[11px]">
          <p className="truncate text-slate-300" title={view.folder}>{view.folder}</p>
          <p role="status" className="text-muted">
            {view.missing
              ? 'The folder is not there. What was read of it can still be searched.'
              : `${count(view.documents, 'document')}${view.reading ? ', reading…' : view.waiting ? `, ${count(view.waiting, 'PDF')} left to read` : ''}.`}
            {view.full && ' There is more in the folder than can be searched, so choose a smaller one.'}
          </p>
          <p className="mt-0.5 text-muted">Switch it on in a chat’s settings.</p>
          {problems.length > 0 && (
            <details className="mt-1 text-muted">
              <summary className="cursor-pointer hover:text-slate-200">{count(problems.length + (view.moreProblems ?? 0), 'document')} cannot be searched</summary>
              <ul className="mt-1 space-y-0.5">
                {problems.map(({ file, why }) => (
                  <li key={file} className="break-words"><span className="text-slate-300">{file}</span>: {why}</li>
                ))}
                {view.moreProblems > 0 && <li>and {view.moreProblems.toLocaleString('en-US')} more</li>}
              </ul>
            </details>
          )}
        </div>
      )}
      {error && <p role="alert" className="mt-1 text-[11px] text-rose-300">{error}</p>}
    </div>
  )
}
