import { Icon, type IconName } from './Icon.js'
import { Logo } from './Logo.js'

const STARTS: [IconName, string][] = [
  ['summarise', 'Summarise'],
  ['pen', 'Write'],
  ['bulb', 'Brainstorm'],
  ['code', 'Code']
]

/** Above the message box of a chat with nothing in it. */
export function Greeting(): React.JSX.Element {
  return (
    <div className="flex flex-1 items-end justify-center gap-4 pb-6">
      <Logo className="h-12 text-text" />
      <h1 className="text-[28px] font-semibold leading-12 tracking-tight text-text">Hello</h1>
    </div>
  )
}

/** Under it: ways to begin a message. Each writes its first word. `onImage` is there when the model reads images. */
export function Starts({ onStart, onImage }: { onStart: (text: string) => void; onImage: (() => void) | null }): React.JSX.Element {
  const look = 'flex items-center gap-2 rounded-full border border-edge py-1.5 pl-3 pr-3.5 text-[13px] text-muted hover:bg-hover hover:text-text'
  return (
    <div className="flex flex-[1.3] flex-wrap content-start justify-center gap-2 px-4 pt-1">
      {STARTS.map(([icon, label]) => (
        <button key={label} type="button" onClick={() => onStart(`${label}: `)} className={look}>
          <Icon name={icon} />
          {label}
        </button>
      ))}
      {onImage && (
        <button type="button" onClick={onImage} className={look}>
          <Icon name="image" />
          Image
        </button>
      )}
    </div>
  )
}
