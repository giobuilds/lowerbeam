import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'

/**
 * Something small that opens for its button: above the message box, so that it
 * never covers what is being written, or below the button from one of its sides. What it is placed in
 * is the nearest positioned parent. Escape, a click elsewhere and leaving it
 * with the keyboard close it. In a menu the arrow keys go up and down.
 */
export function Popover({ kind, label, title, button, buttonClass, className, disabled, below, align = below, squeeze, children }: {
  kind: 'menu' | 'dialog'
  label: string
  title?: string
  button: ReactNode
  buttonClass: string
  className: string
  disabled?: boolean
  below?: 'left' | 'right'
  /** The side it shares with its button. Above, that is the right one unless this says otherwise. */
  align?: 'left' | 'right'
  /** Its button gives way where there is little room. */
  squeeze?: boolean
  children: (close: () => void) => ReactNode
}): React.JSX.Element {
  const [open, setOpen] = useState(false)
  const [place, setPlace] = useState<{ left?: number; right?: number }>({})
  const root = useRef<HTMLDivElement>(null)
  const panel = useRef<HTMLDivElement>(null)
  const trigger = useRef<HTMLButtonElement>(null)

  useEffect(() => {
    if (!open) return
    const find = (what: string): HTMLElement | null | undefined => panel.current?.querySelector<HTMLElement>(what)
    ;(find('[aria-checked=true]:not(:disabled)') ?? find('button:not(:disabled)') ?? panel.current)?.focus()
    const elsewhere = (event: PointerEvent): void => {
      if (!root.current?.contains(event.target as Node)) setOpen(false)
    }
    document.addEventListener('pointerdown', elsewhere)
    return () => document.removeEventListener('pointerdown', elsewhere)
  }, [open])

  const toggle = (): void => {
    const button = trigger.current
    const box = button?.offsetParent
    if (button && box) setPlace(align === 'left' ? { left: button.offsetLeft } : { right: box.clientWidth - button.offsetLeft - button.offsetWidth })
    setOpen(!open)
  }
  const close = (): void => {
    setOpen(false)
    trigger.current?.focus()
  }
  const onKeyDown = (event: KeyboardEvent): void => {
    if (!open) return
    if (event.key === 'Escape') {
      event.stopPropagation()
      close()
    }
    if (kind !== 'menu' || (event.key !== 'ArrowDown' && event.key !== 'ArrowUp')) return
    event.preventDefault()
    const rows = [...(panel.current?.querySelectorAll<HTMLElement>('button:not(:disabled)') ?? [])]
    const at = rows.indexOf(document.activeElement as HTMLElement)
    rows.at(event.key === 'ArrowDown' ? (at + 1) % rows.length : at <= 0 ? -1 : at - 1)?.focus()
  }

  return (
    <div
      ref={root}
      className={squeeze ? 'min-w-0' : 'shrink-0'}
      onKeyDown={onKeyDown}
      onBlur={(event) => {
        if (event.relatedTarget && !root.current?.contains(event.relatedTarget)) setOpen(false)
      }}
    >
      <button ref={trigger} type="button" disabled={disabled} aria-label={label} aria-haspopup={kind} aria-expanded={open} title={title} onClick={toggle} className={buttonClass}>
        {button}
      </button>
      {open && (
        <div ref={panel} role={kind} aria-label={label} tabIndex={-1} style={place} className={`absolute z-20 ${below ? 'top-full mt-1' : 'bottom-full mb-1.5'} rounded-lg border border-edge bg-raised shadow-xl outline-none ${className}`}>
          {children(close)}
        </div>
      )}
    </div>
  )
}
