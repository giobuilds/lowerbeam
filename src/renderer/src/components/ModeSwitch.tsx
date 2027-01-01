import { waitingFor } from '@shared/coding.js'
import { useCodingStore } from '../state/codingStore.js'
import { Icon, type IconName } from './Icon.js'
import type { Tab } from './Sidebar.js'

/** Chat or Work: at the top of the column, or in the title bar where the desktop has such a switch there. */
export function ModeSwitch({ tab, onOpen }: { tab: Tab; onOpen: (tab: Tab) => void }): React.JSX.Element {
  // One run at a time, so there is at most one question.
  const waits = useCodingStore((s) => s.runs.some((run) => waitingFor(run, s.events[run.id] ?? []) !== null))
  const half = (to: 'chat' | 'coding', label: string, icon: IconName): React.JSX.Element => (
    <button
      type="button"
      onClick={() => onOpen(to)}
      aria-current={tab === to ? 'page' : undefined}
      className={`flex flex-1 items-center justify-center gap-1.5 rounded-md px-3 py-1.5 text-[13px] ${tab === to ? 'bg-raised font-semibold text-text ring-1 ring-edge gnome:bg-text/14 gnome:ring-0' : 'text-muted hover:text-text'}`}
    >
      <Icon name={icon} className={tab === to ? 'size-4 text-accent' : 'size-4'} />
      {label}
      {to === 'coding' && waits && <span className="size-2 rounded-full bg-amber-400"><span className="sr-only">, a task waits for you</span></span>}
    </button>
  )
  return (
    <div className="flex gap-0.5 rounded-seg bg-hover p-0.75 gnome:bg-text/8">
      {half('chat', 'Chat', 'chat')}
      {half('coding', 'Work', 'work')}
    </div>
  )
}
