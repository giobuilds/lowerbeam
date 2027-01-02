import type { ReactNode } from 'react'
import { Icon } from './Icon.js'

/** The text field in the box. The box draws the frame, also when the cursor is in it. */
export const BOX_TEXT = 'w-full resize-none bg-transparent px-1 text-[15px] leading-6 text-text outline-none! placeholder:text-muted disabled:opacity-50'
export const BOX_ICON = 'grid size-8 shrink-0 place-items-center rounded-md hover:bg-hover disabled:opacity-40'

/** Where a message or a task is written: the text, and under it one row of small controls. */
export function MessageBox({ children, left, right }: { children: ReactNode; left: ReactNode; right: ReactNode }): React.JSX.Element {
  return (
    <div className="relative mx-auto flex max-w-3xl flex-col gap-2.5 rounded-composer border border-field bg-panel px-2.5 pb-2 pt-3 focus-within:border-accent">
      {children}
      <div className="flex flex-wrap items-center gap-1">
        {left}
        <div className="flex min-w-0 flex-1 basis-80 items-center justify-end gap-1">{right}</div>
      </div>
    </div>
  )
}

export function SendButton({ busy, disabled, onSend, onStop }: { busy: boolean; disabled: boolean; onSend: () => void; onStop: () => void }): React.JSX.Element {
  return busy ? (
    <button type="button" title="Stop" onClick={onStop} className="grid size-8 shrink-0 place-items-center rounded-md border border-field text-text hover:border-rose-500 hover:text-rose-200">
      <Icon name="stop" className="size-4 fill-current" />
      <span className="sr-only">Stop</span>
    </button>
  ) : (
    <button type="button" title="Send" onClick={onSend} disabled={disabled} className="grid size-8 shrink-0 place-items-center rounded-md bg-accent text-on-accent hover:brightness-110 disabled:bg-raised disabled:text-muted disabled:hover:brightness-100">
      <Icon name="send" className="size-4.5" />
      <span className="sr-only">Send</span>
    </button>
  )
}
