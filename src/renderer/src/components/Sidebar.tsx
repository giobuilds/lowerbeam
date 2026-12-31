import type { ServerPhase } from '@shared/types.js'
import { fileName } from '@shared/paths.js'
import { servedModel } from '@shared/served.js'
import { waitingFor } from '@shared/coding.js'
import { useCodingStore } from '../state/codingStore.js'
import { useDownloadStore } from '../state/downloadStore.js'
import { useServerStore } from '../state/serverStore.js'
import { ChatList } from './ChatList.js'
import { Icon, type IconName } from './Icon.js'
import { NetworkBadge } from './NetworkBadge.js'
import { ProjectList } from './ProjectList.js'
import { ICON_BUTTON, LABEL, ROW, row } from './sidebarRow.js'
import { PHASES } from './StatusBadge.js'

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
 * has. The other pages take its place there, with a way back.
 */
export function Sidebar({ tab, back, onOpen }: { tab: Tab; back: 'chat' | 'coding'; onOpen: (tab: Tab) => void }): React.JSX.Element {
  // One run at a time, so there is at most one question.
  const waits = useCodingStore((s) => s.runs.some((run) => waitingFor(run, s.events[run.id] ?? []) !== null))
  const downloads = useDownloadStore((s) => s.jobs.filter((job) => job.state === 'running' || job.state === 'queued').length)

  const half = (to: 'chat' | 'coding', label: string, icon: IconName): React.JSX.Element => (
    <button
      type="button"
      onClick={() => onOpen(to)}
      aria-current={tab === to ? 'page' : undefined}
      className={`flex flex-1 items-center justify-center gap-1.5 rounded-md py-1.5 text-[13px] ${tab === to ? 'bg-raised font-semibold text-text ring-1 ring-edge' : 'text-muted hover:text-text'}`}
    >
      <Icon name={icon} className={tab === to ? 'size-4 text-accent' : 'size-4'} />
      {label}
      {to === 'coding' && waits && <span className="size-2 rounded-full bg-amber-400"><span className="sr-only">, a task waits for you</span></span>}
    </button>
  )

  return (
    <nav aria-label="Main" className="flex w-66 shrink-0 flex-col gap-1 border-r border-edge bg-panel p-2.5">
      <div className="flex gap-0.5 rounded-lg bg-hover p-0.75">
        {half('chat', 'Chat', 'chat')}
        {half('coding', 'Work', 'work')}
      </div>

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

      <ModelPicker />
      <div className="flex items-center gap-1 pt-1">
        <Running onOpen={() => onOpen('server')} />
        <NetworkBadge />
      </div>
      <div className="flex items-center gap-1">
        <button type="button" onClick={() => onOpen('models')} title="Models" aria-label={downloads ? `Models, ${downloads} downloading` : 'Models'} className={`${ICON_BUTTON} relative`}>
          <Icon name="models" className="size-4.5" />
          {downloads > 0 && <span aria-hidden="true" className="absolute right-0 top-0 rounded-full bg-accent px-1 text-[10px] leading-3.5 text-on-accent">{downloads}</span>}
        </button>
        <button type="button" onClick={() => onOpen('settings')} title="Settings" aria-label="Settings" className={ICON_BUTTON}>
          <Icon name="settings" className="size-4.5" />
        </button>
      </div>
    </nav>
  )
}

/** Which model answers, or that none does. */
function Running({ onOpen }: { onOpen: () => void }): React.JSX.Element {
  const phase = useServerStore((s): ServerPhase => s.status?.phase ?? 'stopped')
  const path = useServerStore((s) => (s.status?.phase === 'ready' ? s.status.config?.modelPath : null))
  const sees = useServerStore((s) => servedModel(s.status, s.activeModel)?.modalities?.vision ?? false)
  const { label, dot } = PHASES[phase]
  return (
    <button type="button" onClick={onOpen} title={[path, sees && 'Reads images'].filter(Boolean).join('\n') || 'Server'} className="flex h-8 min-w-0 flex-1 items-center gap-2 rounded-md px-2.5 text-left text-xs text-muted hover:bg-hover hover:text-text">
      <span aria-hidden="true" className={`size-2 shrink-0 rounded-full ${dot}`} />
      <span role="status" className={path ? 'sr-only' : ''}><span className="sr-only">Server: </span>{label}</span>
      {path && <span className="truncate">{fileName(path)}</span>}
    </button>
  )
}

/**
 * In router mode, which model chat and coding send their requests to. Each
 * is listed with what the router is doing with it; picking one that is not
 * loaded loads it on the next request, and may unload another.
 */
function ModelPicker(): React.JSX.Element | null {
  const models = useServerStore((s) => (s.status?.phase === 'ready' ? (s.status.router?.models ?? null) : null))
  const active = useServerStore((s) => servedModel(s.status, s.activeModel)?.id ?? '')
  const setActiveModel = useServerStore((s) => s.setActiveModel)
  const generation = models?.filter((m) => !m.embed) ?? null
  if (!generation || generation.length === 0) return null
  const label = (state: string): string => (state === 'loaded' ? '' : state === 'loading' ? ' (loading)' : state === 'failed' ? ' (failed)' : ' (not loaded)')
  const shown = generation.some((m) => m.id === active) ? active : (generation.find((m) => m.state === 'loaded')?.id ?? generation[0]?.id ?? '')
  return (
    <select
      aria-label="Model to send requests to"
      value={shown}
      onChange={(e) => setActiveModel(e.target.value)}
      title="The model Chat and Work use. One that is not loaded is loaded on the next request."
      className="w-full min-w-0 rounded-md border border-field bg-ink px-2 py-1 text-xs text-text"
    >
      {generation.map((m) => (
        <option key={m.id} value={m.id}>
          {m.id}
          {label(m.state)}
        </option>
      ))}
    </select>
  )
}
