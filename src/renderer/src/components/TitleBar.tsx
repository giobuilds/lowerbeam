import { useEffect, useState } from 'react'
import type { Act, Frame, WindowAct } from '@shared/shortcuts.js'
import { AppMenu } from './AppMenu.js'
import { Logo } from './Logo.js'
import { NetworkBadge } from './NetworkBadge.js'

/** What the window is now. It is asked again when its size changes, which is when that can change. */
export function useFrame(): Frame | null {
  const [frame, setFrame] = useState<Frame | null>(null)
  useEffect(() => {
    let later = 0
    const ask = (): void =>
      void window.llama.frame
        .state()
        .then((now) => {
          document.documentElement.toggleAttribute('data-mica', now.mica)
          setFrame(now)
        })
        .catch(() => {})
    const resized = (): void => {
      window.clearTimeout(later)
      later = window.setTimeout(ask, 60)
    }
    ask()
    window.addEventListener('resize', resized)
    return () => {
      window.clearTimeout(later)
      window.removeEventListener('resize', resized)
    }
  }, [])
  return frame
}

const MARKS = {
  minimize: 'M0 5.5h11',
  maximize: 'M.5.5h10v10H.5z',
  restore: 'M.5 2.5h8v8h-8zM2.5 2.5v-2h8v8h-2',
  close: 'M.5.5l10 10M10.5.5l-10 10'
}

/**
 * The bar at the top of the window, where the system draws none. The window is
 * moved by it, and a double click on it does what it does on any other. It is
 * above the dialogs, so a window with one open can still be closed.
 */
export function TitleBar({ maximized, setup, onAct }: { maximized: boolean; setup: boolean; onAct: (act: Act) => void }): React.JSX.Element {
  const caption = (act: WindowAct, label: string, mark: keyof typeof MARKS, look = 'hover:bg-hover'): React.JSX.Element => (
    // The keyboard has the system's own ways to these, as in every window.
    <button type="button" tabIndex={-1} aria-label={label} title={label} onClick={() => onAct(act)} className={`grid h-full w-11.5 place-items-center text-text ${look}`}>
      <svg viewBox="0 0 11 11" aria-hidden="true" fill="none" stroke="currentColor" className="size-2.75">
        <path d={MARKS[mark]} />
      </svg>
    </button>
  )
  return (
    <div role="banner" className="relative z-60 flex h-10 shrink-0 select-none items-center gap-2 pl-3.5 [app-region:drag]">
      <Logo className="h-5 text-text [&>path]:stroke-1" />
      <span className="text-xs text-muted">Lowerbeam</span>
      <div className="ml-auto flex h-full items-center gap-1.5 [app-region:no-drag]">
        {!setup && <NetworkBadge />}
        <AppMenu below="right" onAct={onAct} />
        <div className="flex h-full">
          {caption('window:minimize', 'Minimise', 'minimize')}
          {maximized ? caption('window:maximize', 'Restore', 'restore') : caption('window:maximize', 'Maximise', 'maximize')}
          {caption('window:close', 'Close window', 'close', 'hover:bg-[#c42b1c] hover:text-white')}
        </div>
      </div>
    </div>
  )
}
