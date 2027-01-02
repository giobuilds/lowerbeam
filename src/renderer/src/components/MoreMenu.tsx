import { useEffect, useState } from 'react'
import { savedNote } from '@shared/chatFiles.js'
import { Confirm } from './Confirm.js'
import { Icon, type IconName } from './Icon.js'
import { ITEM } from './ModelChip.js'
import { Popover } from './Popover.js'

export interface MenuEntry {
  icon: IconName
  label: string
  title?: string
  disabled?: boolean
  onClick: () => void
}

/** What can be done with a whole chat or task, behind the three dots at the end of its header. */
export function MoreMenu({ what, entries, says, onDelete }: {
  what: 'chat' | 'task'
  /** `keep` is for one that saves a file: it says where that went. */
  entries: (keep: (saving: Promise<string | null>) => void) => MenuEntry[]
  /** What someone may want to know before it is deleted. */
  says: string
  /** Null while it cannot be deleted. */
  onDelete: (() => void) | null
}): React.JSX.Element {
  const [note, setNote] = useState<{ text: string; detail: string; failed?: boolean } | null>(null)
  const [asking, setAsking] = useState(false)
  useEffect(() => {
    if (!note) return
    const timer = setTimeout(() => setNote(null), 5000)
    return () => clearTimeout(timer)
  }, [note])
  const keep = (saving: Promise<string | null>): void => {
    void saving.then(
      (path) => { if (path) setNote({ text: savedNote(path), detail: path }) },
      (err: Error) => setNote({ text: 'Could not save it', detail: err.message, failed: true })
    )
  }
  return (
    <>
      {note && <span role="status" title={note.detail} className={`absolute right-4 top-full z-10 mt-1.5 max-w-80 truncate rounded-md border border-edge bg-raised px-3 py-1.5 text-xs shadow-xl ${note.failed ? 'text-rose-300' : 'text-text'}`}>{note.text}</span>}
      <Popover kind="menu" label={`More about this ${what}`} title="More" below="right" buttonClass="grid size-8 place-items-center rounded-md text-muted hover:bg-hover hover:text-text" className="w-52 p-1" button={<Icon name="more" className="size-4.5 stroke-3" />}>
        {(close) => (
          <>
            {entries(keep).map(({ icon, label, title, disabled, onClick }) => (
              <button key={label} type="button" role="menuitem" title={title} disabled={disabled} onClick={() => { close(); onClick() }} className={ITEM}>
                <Icon name={icon} className="size-4 text-muted" />
                {label}
              </button>
            ))}
            <div className="mx-0.5 my-1 h-px bg-edge" />
            <button type="button" role="menuitem" disabled={!onDelete} onClick={() => { close(); setAsking(true) }} className={ITEM}>
              <span className="flex items-center gap-2 text-rose-300">
                <Icon name="trash" className="size-4" />
                Delete
              </span>
            </button>
          </>
        )}
      </Popover>
      {asking && onDelete && <Confirm title={`Delete this ${what}?`} act="Delete" onAct={() => { setAsking(false); onDelete() }} onClose={() => setAsking(false)}>{says}</Confirm>}
    </>
  )
}
