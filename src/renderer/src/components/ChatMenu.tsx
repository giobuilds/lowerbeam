import { useEffect, useState } from 'react'
import { savedNote } from '@shared/chatFiles.js'
import { Icon } from './Icon.js'
import { ITEM } from './ModelChip.js'
import { Popover } from './Popover.js'

/** What can be done with a whole chat. Where a file goes is asked by the system. */
export function ChatMenu({ id }: { id: string }): React.JSX.Element {
  const [note, setNote] = useState<{ text: string; detail: string; failed?: boolean } | null>(null)
  useEffect(() => {
    if (!note) return
    const timer = setTimeout(() => setNote(null), 5000)
    return () => clearTimeout(timer)
  }, [note])
  const save = (format: 'md' | 'json'): void => {
    void window.llama.chat.export(id, format).then(
      (path) => { if (path) setNote({ text: savedNote(path), detail: path }) },
      (err: Error) => setNote({ text: 'Could not save it', detail: err.message, failed: true })
    )
  }
  return (
    <>
      {note && <span role="status" title={note.detail} className={`absolute right-4 top-full z-10 mt-1.5 max-w-80 truncate rounded-md border border-edge bg-raised px-3 py-1.5 text-xs shadow-xl ${note.failed ? 'text-rose-300' : 'text-text'}`}>{note.text}</span>}
      <Popover kind="menu" label="More about this chat" title="More" below="right" buttonClass="grid size-8 place-items-center rounded-md text-muted hover:bg-hover hover:text-text" className="w-52 p-1" button={<Icon name="more" className="size-4.5 stroke-3" />}>
        {(close) => ([['md', 'Export as Markdown'], ['json', 'Export as JSON']] as const).map(([format, label]) => (
          <button key={format} type="button" role="menuitem" onClick={() => { close(); save(format) }} className={ITEM}>
            <Icon name="download" className="size-4 text-muted" />
            {label}
          </button>
        ))}
      </Popover>
    </>
  )
}
