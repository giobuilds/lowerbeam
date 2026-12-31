import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'

/**
 * Something small that opens above the message box, in line with its button, so
 * it never covers what is being written. Escape, a click elsewhere and leaving
 * it with the keyboard close it. In a menu the arrow keys go up and down.
 */
export function Popover({ kind, label, title, button, buttonClass, className, disabled, children }: {
  kind: 'menu' | 'dialog'
  label: string
  title?: string
  button: ReactNode
  buttonClass: string
  className: string
  disabled?: boolean
  children: (close: () => void) => ReactNode
}): React.JSX.Element {
  const [open, setOpen] = useState(false)
  const [right, setRight] = useState(0)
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
    // The message box is what it is placed in.
    const box = button?.offsetParent
    if (button && box) setRight(box.clientWidth - button.offsetLeft - button.offsetWidth)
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
      className="min-w-0"
      onKeyDown={onKeyDown}
      onBlur={(event) => {
        if (event.relatedTarget && !root.current?.contains(event.relatedTarget)) setOpen(false)
      }}
    >
      <button ref={trigger} type="button" disabled={disabled} aria-label={label} aria-haspopup={kind} aria-expanded={open} title={title} onClick={toggle} className={buttonClass}>
        {button}
      </button>
      {open && (
        <div ref={panel} role={kind} aria-label={label} tabIndex={-1} style={{ right }} className={`absolute bottom-full z-20 mb-1.5 rounded-lg border border-edge bg-raised shadow-xl outline-none ${className}`}>
          {children(close)}
        </div>
      )}
    </div>
  )
}
