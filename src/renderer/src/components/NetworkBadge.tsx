import { useEffect, useState } from 'react'
import type { NetworkView } from '@shared/network.js'
import { Icon } from './Icon.js'
import { Toggle } from './page.js'
import { Popover } from './Popover.js'

/**
 * Always visible, so “running locally” is something you can check. What is
 * online, and the switch for it, are behind it. The switch is in Settings too,
 * where what it does not stop is said.
 * The word waits for the main process, so a saved Offline does not flash as Local.
 */
export function NetworkBadge({ below }: { below?: 'right' }): React.JSX.Element {
  const [view, setView] = useState<NetworkView | null>(null)
  const [failed, setFailed] = useState('')

  useEffect(() => {
    void window.llama.network.get().then(setView).catch(() => {})
    return window.llama.network.onChanged(setView)
  }, [])

  if (!view) return <span className="inline-block w-18" aria-hidden="true" />

  const { offline, active } = view
  const online = !offline && active.length > 0
  const look = offline
    ? 'border-field bg-raised font-semibold text-amber-300'
    : online
      ? 'border-edge text-accent hover:bg-hover'
      : 'border-edge text-muted hover:bg-hover hover:text-text'
  const label = offline ? 'Offline' : online ? active.join(' · ') : 'Local'
  const choose = (next: boolean): void => {
    setFailed('')
    void window.llama.network.setOffline(next).then(setView, (err: Error) => setFailed(err.message))
  }

  return (
    <Popover
      kind="dialog"
      label={`${label}: network`}
      title="Network"
      below={below}
      align={below ?? 'left'}
      squeeze
      buttonClass={`flex h-6.5 max-w-full items-center gap-1.5 rounded-md border px-2.5 text-xs gnome:rounded-full kde:rounded-full ${look}`}
      className="w-65 px-3.5 py-2.5 text-[13px] text-text"
      button={
        <>
          <Icon name="globe" className="size-3.5" />
          <span className="max-w-52 truncate">{label}</span>
        </>
      }
    >
      {() => (
        <>
          <p className="font-semibold">{offline ? 'Offline' : online ? 'Online' : 'Local'}</p>
          {online ? (
            <ul className="mt-1.5 space-y-1.5">
              {active.map((what) => (
                <li key={what} className="flex items-center gap-2">
                  <Icon name="globe" className="size-4 text-accent" />
                  <span className="min-w-0">{what}</span>
                </li>
              ))}
            </ul>
          ) : (
            <p className="mt-0.5 text-muted">{offline ? 'Web tools and downloads are paused' : 'Nothing is leaving this computer'}</p>
          )}
          <div className="mt-2.5 flex items-center justify-between border-t border-edge pt-2.5">
            Offline
            <Toggle on={offline} label="Offline" onChange={choose} />
          </div>
          {failed && <p role="alert" className="mt-2 text-xs text-rose-300">{failed}</p>}
        </>
      )}
    </Popover>
  )
}
