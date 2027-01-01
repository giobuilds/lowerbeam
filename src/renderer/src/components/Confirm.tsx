import type { ReactNode } from 'react'
import { BUTTON } from './page.js'
import { useDialog } from './useDialog.js'

/** Asks once more before something that cannot be undone, and says what goes. */
export function Confirm({ title, act, onAct, onClose, children }: {
  title: string
  /** What the button that does it says. */
  act: string
  onAct: () => void
  onClose: () => void
  children: ReactNode
}): React.JSX.Element {
  const panel = useDialog<HTMLDivElement>(onClose)
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-6" onClick={onClose}>
      <div ref={panel} role="dialog" aria-modal="true" aria-label={title} onClick={(e) => e.stopPropagation()} className="w-full max-w-md rounded-lg border border-edge bg-panel p-5 text-[13px]">
        <h2 className="text-base font-semibold">{title}</h2>
        <p className="mt-2 text-muted">{children}</p>
        <div className="mt-5 flex justify-end gap-2">
          <button type="button" autoFocus onClick={onClose} className={BUTTON}>Cancel</button>
          <button type="button" onClick={onAct} className="shrink-0 rounded-md bg-[#c42b1c] px-3 py-1 text-[13px] font-medium text-white hover:brightness-110">{act}</button>
        </div>
      </div>
    </div>
  )
}
