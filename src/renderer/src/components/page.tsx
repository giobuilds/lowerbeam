import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Icon, type IconName } from './Icon.js'

/** What the pages beside Chat and Work are made of: a title, then sections, each a card of rows. */

export const CARD = 'rounded-lg border border-edge bg-panel'
export const ROWS = `${CARD} divide-y divide-edge`
export const BUTTON = 'shrink-0 rounded-md border border-edge px-3 py-1 text-[13px] font-medium hover:bg-hover disabled:cursor-not-allowed disabled:opacity-40'
export const PRIMARY = 'shrink-0 rounded-md border border-transparent bg-accent px-3 py-1 text-[13px] font-medium text-on-accent hover:brightness-110 disabled:cursor-not-allowed disabled:opacity-40'
export const LINK = 'shrink-0 text-[13px] text-accent hover:underline disabled:opacity-40'
export const TAG = 'inline-flex shrink-0 items-center gap-1.5 rounded-full bg-raised px-2.5 py-0.5 text-xs text-muted'
export const INPUT = 'h-8 min-w-0 rounded-md border border-field bg-ink px-2 text-[13px] text-text outline-none focus:border-accent disabled:opacity-50'

export function Page({ title, narrow, from, children }: {
  title: string
  /** For rows with a label at one end and a control at the other. */
  narrow?: boolean
  /** The page it was opened from, which is its way back. */
  from?: { name: string; onOpen: () => void }
  children: ReactNode
}): React.JSX.Element {
  // The title keeps the place of the scroll bar free, as what is under it does, and so stays above it.
  const wide = `mx-auto ${from || narrow ? 'max-w-[820px]' : 'max-w-[980px]'}`
  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="shrink-0 overflow-hidden px-6 [scrollbar-gutter:stable]">
        <div className={`flex h-12 items-center gap-1 text-sm font-semibold ${wide}`}>
          {from && (
            <>
              <button type="button" onClick={from.onOpen} className="rounded-md py-0.5 text-muted hover:text-text hover:underline">{from.name}</button>
              <Icon name="closed" className="size-3.5 text-muted" />
            </>
          )}
          <h1 className="min-w-0 truncate">{title}</h1>
        </div>
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto px-6 pb-6 [scrollbar-gutter:stable]">
        <div className={`flex flex-col gap-5 ${wide}`}>{children}</div>
      </div>
    </div>
  )
}

export function Section({ title, aside, children }: { title: string; aside?: ReactNode; children: ReactNode }): React.JSX.Element {
  return (
    <section aria-label={title} className="min-w-0">
      <div className="relative mb-1.5 flex min-h-7 items-center gap-2">
        <h2 className="text-[13px] font-semibold text-muted">{title}</h2>
        <span className="flex-1" />
        {aside}
      </div>
      {children}
    </section>
  )
}

export function Row({ icon, label, hint, title, children }: { icon?: IconName; label: ReactNode; hint?: ReactNode; title?: string; children?: ReactNode }): React.JSX.Element {
  return (
    <div title={title} className="flex min-h-11 items-center gap-3 px-3.5 py-1.5 text-[13px]">
      {icon && <Icon name={icon} className="size-4 text-muted" />}
      <div className="min-w-0 flex-1">
        <div className="truncate font-medium">{label}</div>
        {hint && <div className="text-xs text-muted">{hint}</div>}
      </div>
      {children}
    </div>
  )
}

export function IconButton({ icon, label, spin, danger, onClick, disabled, title }: {
  icon: IconName
  label: string
  spin?: boolean
  danger?: boolean
  disabled?: boolean
  /** Why it is off. */
  title?: string
  onClick: () => void
}): React.JSX.Element {
  return (
    <button
      type="button"
      aria-label={label}
      title={title ?? label}
      disabled={disabled}
      onClick={onClick}
      className={`grid size-7 shrink-0 place-items-center rounded-md text-muted hover:bg-hover disabled:opacity-40 ${danger ? 'hover:text-rose-300' : 'hover:text-text'}`}
    >
      <Icon name={icon} className={spin ? 'size-4 animate-spin' : 'size-4'} />
    </button>
  )
}

export function Toggle({ on, label, disabled, onChange }: { on: boolean; label: string; disabled?: boolean; onChange: (on: boolean) => void }): React.JSX.Element {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!on)}
      className={`relative h-5.5 w-10 shrink-0 rounded-full disabled:opacity-40 ${on ? 'bg-accent' : 'bg-field'}`}
    >
      <span className={`absolute top-[3px] size-4 rounded-full bg-panel transition-[left] ${on ? 'left-[21px]' : 'left-[3px]'}`} />
    </button>
  )
}

/** One of a few, with all of them in view. An option can say what it does, to whoever points at it. */
export function Choice<T extends string>({ label, value, options, disabled, onChange }: { label: string; value: T; options: readonly (readonly [T, string, string?])[]; disabled?: boolean; onChange: (value: T) => void }): React.JSX.Element {
  return (
    <div role="group" aria-label={label} className="flex shrink-0 gap-0.5 rounded-seg bg-hover p-0.75">
      {options.map(([id, name, does]) => (
        <button
          key={id}
          type="button"
          aria-pressed={id === value}
          disabled={disabled}
          title={does}
          onClick={() => onChange(id)}
          className={`rounded-md px-3 py-1 text-[13px] disabled:opacity-40 ${id === value ? 'bg-raised font-semibold text-text ring-1 ring-edge' : 'text-muted hover:text-text'}`}
        >
          {name}
        </button>
      ))}
    </div>
  )
}

/** What few people need, folded away. Nothing in it runs until it is opened. */
export function Fold({ title, open: first = false, children }: { title: string; open?: boolean; children: ReactNode }): React.JSX.Element {
  const [open, setOpen] = useState(first)
  const top = useRef<HTMLDivElement>(null)
  // Whoever is sent here for something in it sees it at once.
  useEffect(() => {
    if (first) top.current?.scrollIntoView()
  }, [first])
  return (
    <div ref={top} className={CARD}>
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="flex w-full items-center gap-2 px-3.5 py-2.5 text-left text-[13px] font-semibold">
        <Icon name={open ? 'open' : 'closed'} className="size-3.5 text-muted" />
        {title}
      </button>
      {open && <div className="flex flex-col gap-5 border-t border-edge p-3.5">{children}</div>}
    </div>
  )
}

/** A line that says what went wrong, and goes away when it is read. */
export function Problem({ children, onDismiss, onWhy }: { children: ReactNode; onDismiss?: () => void; onWhy?: () => void }): React.JSX.Element {
  return (
    <p role="alert" className="flex items-start gap-3 rounded-lg border border-rose-800 bg-rose-950/40 px-3.5 py-2 text-[13px] text-rose-200">
      <span className="min-w-0 flex-1 break-words">{children}</span>
      {onWhy && <button type="button" onClick={onWhy} className="shrink-0 font-medium hover:underline">See why</button>}
      {onDismiss && <button type="button" onClick={onDismiss} className="shrink-0 font-medium hover:underline">Dismiss</button>}
    </p>
  )
}
