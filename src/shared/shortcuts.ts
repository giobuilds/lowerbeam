/** What only the window can do. `src-tauri/src/frame.rs` has the same list. */
export const WINDOW_ACTS = [
  'window:drag',
  'window:minimize',
  'window:maximize',
  'window:close',
  'view:fullscreen',
  'view:zoom-in',
  'view:zoom-out',
  'view:zoom-reset',
  'view:reload',
  'view:devtools',
  'app:quit'
] as const
export type WindowAct = (typeof WINDOW_ACTS)[number]

/** What the page does by itself. */
export type PageAct =
  | 'chat:new'
  | 'tab:chat'
  | 'tab:coding'
  | 'tab:models'
  | 'tab:tools'
  | 'tab:settings'
  | 'server:start'
  | 'server:stop'
  | 'models:rescan'
  | 'help:flags'
  | 'help:about'
  | 'setup:again'

export type Act = WindowAct | PageAct

/** The desktop whose font, corners and title bar the page has. `neutral` is for every other one. */
export type Look = 'windows' | 'gnome' | 'kde' | 'neutral'

/** `auto` is the look of the desktop the app is on. */
export type LookChoice = 'auto' | Look

export interface Frame {
  look: Look
  /** What the settings say. */
  chosen: LookChoice
  /** The system draws the edge of the window. Where it does not, the page does. */
  edged: boolean
  mica: boolean
  maximized: boolean
  fullscreen: boolean
}

interface Keys {
  key: string
  code: string
  ctrlKey: boolean
  shiftKey: boolean
  altKey: boolean
  metaKey: boolean
}

const PAGES: PageAct[] = ['tab:chat', 'tab:coding', 'tab:models', 'tab:tools', 'tab:settings']
const WITH_CTRL: Record<string, Act> = {
  n: 'chat:new',
  enter: 'server:start',
  '.': 'server:stop',
  '+': 'view:zoom-in',
  '=': 'view:zoom-in',
  '-': 'view:zoom-out',
  r: 'view:reload',
  m: 'window:minimize',
  w: 'window:close',
  q: 'app:quit'
}
const WITH_CTRL_SHIFT: Record<string, Act> = {
  r: 'models:rescan',
  i: 'view:devtools',
  // On many keyboards plus is on the shifted key.
  '+': 'view:zoom-in'
}

/** What these keys do in the app, or null when they are for whoever is typing. */
export function shortcut(e: Keys): Act | null {
  // AltGr says it is Ctrl and Alt, and writes a character.
  if (e.altKey || e.metaKey) return null
  if (!e.ctrlKey) return e.shiftKey ? null : e.key === 'F1' ? 'help:flags' : e.key === 'F11' ? 'view:fullscreen' : null
  const key = e.key.toLowerCase()
  if (e.shiftKey) return WITH_CTRL_SHIFT[key] ?? null
  // By the place of the key: the row of digits writes other characters on some keyboards.
  const digit = /^(?:Digit|Numpad)(\d)$/.exec(e.code)?.[1]
  if (digit) return digit === '0' ? 'view:zoom-reset' : (PAGES[Number(digit) - 1] ?? null)
  return WITH_CTRL[key] ?? null
}
