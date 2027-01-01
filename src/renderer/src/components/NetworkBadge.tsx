import { useEffect, useState } from 'react'
import type { NetworkView } from '@shared/network.js'
import { Icon } from './Icon.js'

/**
 * Always visible, so “running locally” is something you can check.
 * The same control is in Settings, under Network.
 * The word waits for the main process, so a saved Offline does not flash as Local.
 */
export function NetworkBadge(): React.JSX.Element {
  const [view, setView] = useState<NetworkView | null>(null)

  useEffect(() => {
    let stop = (): void => {}
    void window.llama.network.get().then(setView).catch(() => {})
    stop = window.llama.network.onChanged(setView)
    return () => stop()
  }, [])

  if (!view) return <span className="inline-block w-18" aria-hidden="true" />

  const label = view.offline ? 'Offline' : view.active.length > 0 ? view.active.join(' · ') : 'Local'
  // What Offline does not stop is said in Settings, beside its switch.
  const title = view.offline
    ? 'Click to go online'
    : view.active.length > 0
      ? 'Using the internet. Click to go offline.'
      : 'Nothing is leaving this computer. Click to go offline.'
  const look = view.offline
    ? 'border-field bg-raised font-semibold text-amber-300'
    : view.active.length > 0
      ? 'border-edge text-accent hover:bg-hover'
      : 'border-edge text-muted hover:bg-hover hover:text-text'

  return (
    <button
      type="button"
      aria-pressed={view.offline}
      title={title}
      onClick={() => {
        void window.llama.network.setOffline(!view.offline).then(setView).catch(() => {})
      }}
      className={`flex h-6.5 max-w-64 min-w-0 items-center gap-1.5 rounded-md border px-2.5 text-xs gnome:rounded-full kde:rounded-full ${look}`}
    >
      <Icon name="globe" className="size-3.5" />
      <span className="truncate">{label}</span>
    </button>
  )
}
