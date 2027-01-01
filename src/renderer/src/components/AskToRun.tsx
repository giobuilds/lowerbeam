import { useState, type ReactNode } from 'react'
import { Icon, type IconName } from './Icon.js'
import { BUTTON, LINK, PRIMARY } from './page.js'

/** Longer than this, a value is cut until the person asks for the rest. */
const CUT = 300

/** Nothing is sent before this is answered. It shows what will be. */
export function AskToRun({ icon, title, waits, args, onAnswer, children }: {
  icon: IconName
  title: string
  /** What is waiting for the answer. */
  waits: string
  args: [name: string, value: string][]
  /** False when the answer was not taken, so that it can be given again. */
  onAnswer: (allow: boolean) => Promise<boolean>
  children: ReactNode
}): React.JSX.Element {
  const [sent, setSent] = useState(false)
  const [whole, setWhole] = useState(false)
  const long = args.some(([, value]) => value.length > CUT)
  const answer = (allow: boolean): void => {
    setSent(true)
    void onAnswer(allow).then((taken) => {
      if (!taken) setSent(false)
    })
  }

  return (
    <section aria-label={title} className="flex flex-col gap-2 rounded-lg border border-amber-800 bg-panel p-3.5 text-[13px]">
      <div className="flex items-center gap-2">
        <Icon name={icon} className="size-4 text-muted" />
        <h3 className="font-semibold">{title}</h3>
        <span className="ml-auto flex items-center gap-1.5 text-xs text-amber-200"><Icon name="clock" className="size-3.5" />{waits}</span>
      </div>
      {children}
      <p className="text-xs text-muted">{args.length > 0 ? 'It will send' : 'It sends nothing with it'}</p>
      {args.length > 0 && (
        <dl className="max-h-80 space-y-1 overflow-y-auto rounded-md bg-ink p-2.5 text-xs">
          {args.map(([name, value]) => (
            <div key={name} className="flex gap-3">
              <dt className="w-24 shrink-0 truncate font-mono text-muted" title={name}>
                {name}
              </dt>
              <dd className="min-w-0 whitespace-pre-wrap break-words text-text">
                {whole || value.length <= CUT ? value : `${value.slice(0, CUT)}…`}
              </dd>
            </div>
          ))}
        </dl>
      )}
      {long && (
        <button type="button" aria-expanded={whole} onClick={() => setWhole(!whole)} className={`${LINK} self-start`}>
          {whole ? 'Show less' : 'Show more'}
        </button>
      )}
      <div className="flex justify-end gap-2">
        <button type="button" disabled={sent} onClick={() => answer(false)} className={BUTTON}>Don’t allow</button>
        <button type="button" disabled={sent} onClick={() => answer(true)} className={PRIMARY}>Allow</button>
      </div>
    </section>
  )
}
