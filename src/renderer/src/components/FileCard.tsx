import { useMemo, useState } from 'react'
import { fileSize, isMarkdown, isPdf, pdfName, savedNote, type ChatFile } from '@shared/chatFiles.js'
import { renderMarkdown } from '../api/markdown.js'
import { copyCode } from './copyCode.js'
import { Icon } from './Icon.js'
import { BUTTON, CARD, IconButton } from './page.js'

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
    <div className={`${CARD} mt-2 text-[13px]`}>
      <div className="flex min-h-11 items-center gap-2 px-3.5 py-1.5">
        <Icon name="file" className="size-4 text-muted" />
        <span className="min-w-0 truncate font-medium" title={file.name}>{file.name}</span>
        <span className="shrink-0 text-xs text-muted">{isPdf(file.name) ? 'PDF' : fileSize(file.content)}</span>
        {note && <span role="status" className={`min-w-0 truncate text-xs ${note.failed ? 'text-rose-300' : 'text-muted'}`} title={note.detail}>{note.text}</span>}
        <span className="flex-1" />
        <IconButton icon={open ? 'open' : 'eye'} label={open ? 'Hide' : 'Preview'} onClick={() => setOpen(!open)} />
        {isMarkdown(file.name) && !isPdf(file.name) && (
          <button type="button" title="Save as PDF" onClick={() => void save({ ...file, name: pdfName(file.name) })} className={BUTTON}>PDF</button>
        )}
        <button type="button" onClick={() => void save(file)} className={BUTTON}>Download</button>
      </div>
      {open &&
        (html !== null ? (
          // Sanitised in renderMarkdown, like a reply.
          <div className="markdown max-h-96 overflow-auto border-t border-edge p-3.5 text-sm text-text" onClick={copyCode} dangerouslySetInnerHTML={{ __html: html }} />
        ) : (
          <pre className="max-h-96 overflow-auto whitespace-pre-wrap border-t border-edge p-3.5 text-xs text-text">{file.content}</pre>
        ))}
    </div>
  )
}
