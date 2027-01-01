import { useDocumentsStore } from '../state/documentsStore.js'
import { BUTTON, IconButton, Row } from './page.js'

const count = (some: number, one: string): string => `${some.toLocaleString('en-US')} ${one}${some === 1 ? '' : 's'}`

/** The folder that Search documents looks in: choosing it, and what was found there. */
export function DocumentsFolder(): React.JSX.Element {
  const view = useDocumentsStore((s) => s.view)
  const error = useDocumentsStore((s) => s.error)
  const { choose, forget } = useDocumentsStore.getState()
  const problems = view?.problems ?? []
  const found = view?.folder && [
    view.folder.split(/[\\/]/).filter(Boolean).at(-1),
    view.missing ? 'Folder not found. What was read can still be searched.' : count(view.documents, 'document'),
    !view.missing && view.reading && 'Reading…',
    !view.missing && !view.reading && view.waiting > 0 && `${count(view.waiting, 'PDF')} left to read`,
    view.full && 'Too much to search all of it'
  ].filter(Boolean).join(' · ')
  return (
    <div>
      <Row
        icon="folder"
        label="Search documents"
        title={view?.folder ?? 'PDFs, Word files, notes and web pages'}
        hint={error ? <span role="alert" className="text-rose-300">{error}</span> : found && <span role="status">{found}</span>}
      >
        <button type="button" onClick={() => void choose()} className={BUTTON}>{view?.folder ? 'Change folder' : 'Choose folder'}</button>
        {view?.folder && <IconButton icon="close" label="Stop using this folder" onClick={() => void forget()} />}
      </Row>
      {problems.length > 0 && (
        <details className="px-3.5 pb-2 pl-10.5 text-xs text-muted">
          <summary className="cursor-pointer hover:text-text">{count(problems.length + (view?.moreProblems ?? 0), 'document')} cannot be searched</summary>
          <ul className="mt-1 space-y-0.5">
            {problems.map(({ file, why }) => <li key={file} className="break-words"><span className="text-text">{file}</span>: {why}</li>)}
            {view!.moreProblems > 0 && <li>and {view!.moreProblems.toLocaleString('en-US')} more</li>}
          </ul>
        </details>
      )}
    </div>
  )
}
