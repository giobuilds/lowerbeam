import { useState } from 'react'
import { Icon, type IconName } from './Icon.js'
import { ICON_BUTTON, ROW } from './sidebarRow.js'

/** The first row of the column on the left: what begins something new, and the search through what is there. */
export function ColumnTop({ icon, label, search, disabled, query, onAct, onQuery }: {
  icon: IconName
  label: string
  /** What the search is called. */
  search: string
  disabled?: boolean
  query: string
  onAct: () => void
  onQuery: (query: string) => void
}): React.JSX.Element {
  const [open, setOpen] = useState(false)
  const show = (on: boolean): void => {
    setOpen(on)
    onQuery('')
  }
  return (
    <>
      <div className="flex items-center">
        <button type="button" disabled={disabled} onClick={onAct} className={`${ROW} font-semibold hover:bg-hover disabled:opacity-40`}>
          <Icon name={icon} />
          {label}
        </button>
        <button type="button" onClick={() => show(!open)} aria-label={search} aria-expanded={open} title={search} className={ICON_BUTTON}>
          <Icon name="search" />
        </button>
      </div>
      {open && (
        <input
          autoFocus
          aria-label={search}
          type="search"
          value={query}
          onChange={(e) => onQuery(e.target.value)}
          onKeyDown={(e) => e.key === 'Escape' && show(false)}
          placeholder={search}
          spellCheck={false}
          className="w-full rounded-md border border-field bg-ink px-2.5 py-1.5 text-xs outline-none focus:border-accent"
        />
      )}
    </>
  )
}
