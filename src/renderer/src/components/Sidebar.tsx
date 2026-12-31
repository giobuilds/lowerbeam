import { useDownloadStore } from '../state/downloadStore.js'
import { ChatList } from './ChatList.js'
import { Icon, type IconName } from './Icon.js'
import { ModeSwitch } from './ModeSwitch.js'
import { ProjectList } from './ProjectList.js'
import { ICON_BUTTON, LABEL, ROW, row } from './sidebarRow.js'

export type Tab = 'chat' | 'server' | 'models' | 'tuning' | 'coding' | 'tools' | 'settings'

const LIBRARY: [Tab, string, IconName][] = [
  ['models', 'Models', 'models'],
  ['server', 'Server', 'server'],
  ['tuning', 'Tuning', 'tuning'],
  ['tools', 'Tools', 'tools'],
  ['settings', 'Settings', 'settings']
]

/**
 * The one column on the left: Chat or Work, and under it what each of them
 * has. The other pages take its place there, with a way back. The title bar
 * can have the switch instead. `foot` is what it has, for when there is none.
 */
export function Sidebar({ tab, back, modes, foot, onOpen }: { tab: Tab; back: 'chat' | 'coding'; modes: boolean; foot: React.ReactNode; onOpen: (tab: Tab) => void }): React.JSX.Element {
  const downloads = useDownloadStore((s) => s.jobs.filter((job) => job.state === 'running' || job.state === 'queued').length)

  return (
    <nav aria-label="Main" className="flex w-(--column-w) shrink-0 flex-col gap-1 border-r border-edge bg-column p-2.5">
      {modes && <ModeSwitch tab={tab} onOpen={onOpen} />}

      {tab === 'chat' ? <ChatList /> : tab === 'coding' ? <ProjectList /> : (
        <div className="flex min-h-0 flex-1 flex-col overflow-y-auto">
          <button type="button" onClick={() => onOpen(back)} className={`${ROW} flex-none font-semibold hover:bg-hover`}>
            <Icon name="back" />
            Back
          </button>
          <p className={LABEL}>Library</p>
          {LIBRARY.map(([to, label, icon]) => (
            <button key={to} type="button" onClick={() => onOpen(to)} aria-current={tab === to ? 'page' : undefined} className={`${row(tab === to)} flex-none`}>
              <Icon name={icon} />
              {label}
            </button>
          ))}
        </div>
      )}

      <div className="flex items-center gap-1">
        <button type="button" onClick={() => onOpen('models')} title="Models" aria-label={downloads ? `Models, ${downloads} downloading` : 'Models'} className={`${ICON_BUTTON} relative`}>
          <Icon name="models" className="size-4.5" />
          {downloads > 0 && <span aria-hidden="true" className="absolute right-0 top-0 rounded-full bg-accent px-1 text-[10px] leading-3.5 text-on-accent">{downloads}</span>}
        </button>
        <button type="button" onClick={() => onOpen('settings')} title="Settings" aria-label="Settings" className={ICON_BUTTON}>
          <Icon name="settings" className="size-4.5" />
        </button>
        {foot && <div className="relative ml-auto flex min-w-0 items-center gap-1">{foot}</div>}
      </div>
    </nav>
  )
}
