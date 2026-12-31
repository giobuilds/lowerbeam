import { useEffect, useState } from 'react'
import type { Act, Frame, Look, WindowAct } from '@shared/shortcuts.js'
import { useCodingStore } from '../state/codingStore.js'
import { AppMenu } from './AppMenu.js'
import { Icon } from './Icon.js'
import { Logo } from './Logo.js'
import { ModeSwitch } from './ModeSwitch.js'
import { NetworkBadge } from './NetworkBadge.js'
import type { Tab } from './Sidebar.js'

/** What the window is now. It is asked again when its size changes, which is when that can change. */
export function useFrame(): Frame | null {
  const [frame, setFrame] = useState<Frame | null>(null)
  useEffect(() => {
    let later = 0
    const show = (now: Frame): void => {
      const root = document.documentElement
      root.dataset.look = now.look
      root.toggleAttribute('data-mica', now.mica)
      root.toggleAttribute('data-filled', now.maximized || now.fullscreen)
      setFrame(now)
    }
    const ask = (): void => void window.llama.frame.state().then(show, () => setFrame((was) => was ?? { look: 'neutral', mica: false, maximized: false, fullscreen: false }))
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

/** The bar, and the buttons of the window in it. */
const LOOKS: Record<Look, { bar: string; button: string; close: string }> = {
  windows: { bar: 'pl-3.5', button: 'h-(--title-h) w-11.5 hover:bg-hover', close: 'h-(--title-h) w-11.5 hover:bg-[#c42b1c] hover:text-white' },
  gnome: { bar: 'border-b border-edge bg-column px-2', button: '', close: 'size-8.5 rounded-full bg-raised hover:bg-hover' },
  kde: { bar: 'border-b border-edge bg-column pl-2 pr-1.5', button: 'size-6.5 rounded-md hover:bg-hover', close: 'size-6.5 rounded-md hover:bg-hover' },
  neutral: { bar: 'border-b border-edge bg-column pl-3.5 pr-2', button: 'size-8.5 rounded-md hover:bg-hover', close: 'size-8.5 rounded-md hover:bg-hover' }
}
const FLAT = 'grid size-8.5 place-items-center rounded-md text-text hover:bg-hover disabled:opacity-40'

/**
 * The bar at the top of the window, as the desktop's own programs have it. The
 * window is moved by it, and a double click on it does what it does on any
 * other. It is above the dialogs, so a window with one open can still be closed.
 */
export function TitleBar({ frame, setup, tab, back, column, onColumn, onOpen, onAct }: {
  frame: Frame
  setup: boolean
  tab: Tab
  back: 'chat' | 'coding'
  column: boolean
  onColumn: (open: boolean) => void
  onOpen: (tab: Tab) => void
  onAct: (act: Act) => void
}): React.JSX.Element {
  const starting = useCodingStore((s) => s.starting)
  const { look, maximized } = frame
  const gnome = look === 'gnome'
  const caption = (act: WindowAct, label: string, mark: keyof typeof MARKS, part: 'button' | 'close' = 'button'): React.JSX.Element => (
    // The keyboard has the system's own ways to these, as in every window.
    <button type="button" tabIndex={-1} aria-label={label} title={label} onClick={() => onAct(act)} className={`grid place-items-center text-text ${LOOKS[look][part]}`}>
      <svg viewBox="0 0 11 11" aria-hidden="true" fill="none" stroke="currentColor" className="size-2.75">
        <path d={MARKS[mark]} />
      </svg>
    </button>
  )
  // Windows moves the window by itself, and nothing of it comes here. WebKitGTK does not.
  const onMouseDown = (event: React.MouseEvent): void => {
    if (event.button !== 0 || (event.target as Element).closest('button, [role=menu]')) return
    event.preventDefault()
    onAct(event.detail === 2 ? 'window:maximize' : 'window:drag')
  }
  return (
    <div role="banner" onMouseDown={onMouseDown} className={`relative z-60 flex h-(--title-h) shrink-0 select-none items-center gap-2 [app-region:drag] ${LOOKS[look].bar}`}>
      {!gnome ? (
        <>
          <Logo className="h-5 text-text [&>path]:stroke-1" />
          <span className={look === 'kde' ? 'text-[13px] text-text' : 'text-xs text-muted'}>Lowerbeam</span>
        </>
      ) : setup ? (
        <b className="absolute left-1/2 -translate-x-1/2 text-sm">Lowerbeam</b>
      ) : (
        <>
          <div className="flex gap-1.5 [app-region:no-drag]">
            <button type="button" aria-label="Sidebar" title="Sidebar" aria-pressed={column} onClick={() => onColumn(!column)} className={FLAT}>
              <Icon name="column" className="size-4.5" />
            </button>
            {back === 'coding' ? (
              <button
                type="button"
                aria-label="Open folder"
                title="Open folder"
                disabled={starting}
                onClick={() => {
                  onOpen('coding')
                  void useCodingStore.getState().pickProject()
                }}
                className={FLAT}
              >
                <Icon name="folder" className="size-4.5" />
              </button>
            ) : (
              <button type="button" aria-label="New chat" title="New chat" onClick={() => onAct('chat:new')} className={FLAT}>
                <Icon name="pen" className="size-4.5" />
              </button>
            )}
          </div>
          <nav aria-label="Chat or Work" className="absolute left-1/2 -translate-x-1/2 [app-region:no-drag]">
            <ModeSwitch tab={tab} onOpen={onOpen} />
          </nav>
        </>
      )}
      <div className="ml-auto flex items-center gap-1.5 [app-region:no-drag]">
        {!setup && <NetworkBadge />}
        <AppMenu below="right" icon={gnome || look === 'kde' ? 'menu' : 'more'} onAct={onAct} />
        <div className={look === 'windows' ? 'flex' : 'flex gap-1.5'}>
          {/* GNOME has only the one. A double click on the bar fills the screen. */}
          {!gnome && caption('window:minimize', 'Minimise', 'minimize')}
          {!gnome && (maximized ? caption('window:maximize', 'Restore', 'restore') : caption('window:maximize', 'Maximise', 'maximize'))}
          {caption('window:close', 'Close window', 'close', 'close')}
        </div>
      </div>
    </div>
  )
}
