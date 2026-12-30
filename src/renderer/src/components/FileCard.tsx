import { useMemo, useState } from 'react'
import { fileSize, isMarkdown, isPdf, pdfName, savedNote, type ChatFile } from '@shared/chatFiles.js'
import { renderMarkdown } from '../api/markdown.js'
import { copyCode } from './copyCode.js'

/** How a save went. `detail` is the whole of it, shown on hover. */
interface SaveNote {
  text: string
  detail: string
  failed: boolean
}

/** Ask where to save a file, and say how it went. A name ending in .pdf makes a PDF of its Markdown. */
export function useSaveFile(): { note: SaveNote | null; save: (file: ChatFile) => Promise<void> } {
  const [note, setNote] = useState<SaveNote | null>(null)
  const save = async (file: ChatFile): Promise<void> => {
    try {
      const path = isPdf(file.name)
        ? await window.llama.chat.savePdf(file.name, renderMarkdown(file.content))
        : await window.llama.chat.saveFile(file.name, file.content)
      if (path) setNote({ text: savedNote(path), detail: path, failed: false })
    } catch (err) {
      const text = `Could not save it: ${(err as Error).message}`
      setNote({ text, detail: text, failed: true })
    }
  }
  return { note, save }
}

/** A file the model wrote. It is in the chat only, until it is downloaded. */
export function FileCard({ file }: { file: ChatFile }): React.JSX.Element {
  const [open, setOpen] = useState(false)
  const { note, save } = useSaveFile()
  const html = useMemo(() => (open && isMarkdown(file.name) ? renderMarkdown(file.content) : null), [open, file])

  return (
    <div className="mt-2 rounded border border-edge bg-ink/50 px-3 py-2">
      <div className="flex items-center gap-3 text-xs">
        <span className="min-w-0 flex-1 truncate font-medium text-slate-200" title={file.name}>{file.name}</span>
        <span className="shrink-0 text-[11px] text-muted">{isPdf(file.name) ? 'PDF' : fileSize(file.content)}</span>
        <button type="button" onClick={() => setOpen(!open)} aria-expanded={open} className="shrink-0 text-muted hover:text-accent">
          {open ? 'Hide' : 'Preview'}
        </button>
        {isMarkdown(file.name) && !isPdf(file.name) && (
          <button type="button" onClick={() => void save({ ...file, name: pdfName(file.name) })} className="shrink-0 text-muted hover:text-accent">
            Save as PDF
          </button>
        )}
        <button
          type="button"
          onClick={() => void save(file)}
          className="shrink-0 rounded border border-edge px-2 py-1 text-slate-200 hover:border-accent"
        >
          Download
        </button>
      </div>
      {note && (
        <p role="status" className={`mt-1 truncate text-[11px] ${note.failed ? 'text-rose-300' : 'text-muted'}`} title={note.detail}>
          {note.text}
        </p>
      )}
      {open &&
        (html !== null ? (
          // Sanitised in renderMarkdown, like a reply.
          <div className="markdown mt-2 max-h-96 overflow-auto rounded bg-ink p-3 text-sm text-slate-100" onClick={copyCode} dangerouslySetInnerHTML={{ __html: html }} />
        ) : (
          <pre className="mt-2 max-h-96 overflow-auto whitespace-pre-wrap rounded bg-ink p-3 text-[11px] text-slate-200">{file.content}</pre>
        ))}
    </div>
  )
}
