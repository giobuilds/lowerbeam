import { useEffect, useState } from 'react'
import { LaunchPanel } from './views/LaunchPanel.js'
import { LogPane } from './views/LogPane.js'
import { Chat } from './views/Chat.js'
import { Downloads } from './views/Downloads.js'
import { Tuning } from './views/Tuning.js'
import { Coding } from './views/Coding.js'
import { subscribeToMain, useServerStore } from './state/serverStore.js'
import { useChatStore } from './state/chatStore.js'
import { subscribeToDownloads, useDownloadStore } from './state/downloadStore.js'
import { subscribeToBench } from './state/benchStore.js'
import { FlagReference } from './components/FlagReference.js'
import type { HeldLink } from '@shared/types.js'
import { HeldLinkDialog } from './components/HeldLinkDialog.js'
import { ToolSettings } from './components/ToolSettings.js'
import { AppSettings } from './components/AppSettings.js'
import { About } from './components/About.js'
import { CodingHelp } from './components/CodingHelp.js'
import { ErasedBanner } from './components/ErasedBanner.js'
import { UpdateBanner } from './components/UpdateBanner.js'
import { waitingFor } from '@shared/coding.js'
import { subscribeToCoding, useCodingStore } from './state/codingStore.js'
import { isWebUrl } from '@shared/url.js'
import { servedModel } from '@shared/served.js'
import { StatusBadge } from './components/StatusBadge.js'
import { NetworkBadge } from './components/NetworkBadge.js'
import { InstalledModels } from './components/InstalledModels.js'
import { fileName } from '@shared/paths.js'

type Tab = 'chat' | 'server' | 'models' | 'tuning' | 'coding'

export default function App(): React.JSX.Element {
  const init = useServerStore((s) => s.init)
  const status = useServerStore((s) => s.status)
  const vision = useServerStore((s) => servedModel(s.status, s.activeModel)?.modalities?.vision ?? false)
  const [tab, setTab] = useState<Tab>('chat')
  const [showFlags, setShowFlags] = useState(false)
  const [showTools, setShowTools] = useState(false)
  const [showSettings, setShowSettings] = useState(false)
  const [showAbout, setShowAbout] = useState(false)
  const [showCodingHelp, setShowCodingHelp] = useState(false)
  const [heldLink, setHeldLink] = useState<HeldLink | null>(null)

  const activeDownloads = useDownloadStore(
    (s) => s.jobs.filter((j) => j.state === 'running' || j.state === 'queued').length
  )

  // One run at a time, so there is at most one question.
  const codingWaits = useCodingStore((s) => s.runs.some((run) => waitingFor(run, s.events[run.id] ?? []) !== null))

  useEffect(() => {
    void init()
    const offServer = subscribeToMain()
    const offDownloads = subscribeToDownloads()
    const offBench = subscribeToBench()
    const offCoding = subscribeToCoding()

    // The menu does not act on the app directly; it asks the UI to do the same
    // things its buttons do, so there is one path to every action.
    const offMenu = window.llama.menu.onAction((action) => {
      switch (action) {
        case 'tab:chat': setTab('chat'); break
        case 'tab:server': setTab('server'); break
        case 'tab:models': setTab('models'); break
        case 'tab:tuning': setTab('tuning'); break
        case 'tab:coding': setTab('coding'); break
        case 'help:flags': setShowFlags(true); break
        case 'help:coding': setShowCodingHelp(true); break
        case 'tools:configure': setShowTools(true); break
        case 'settings:open': setShowSettings(true); break
        case 'help:about': setShowAbout(true); break
        case 'chat:new':
          setTab('chat')
          void useChatStore.getState().create()
          break
        case 'server:start': void useServerStore.getState().start(); break
        case 'server:stop': void useServerStore.getState().stop(); break
        case 'server:verify':
          setTab('server')
          void useServerStore.getState().runHealthCheck()
          break
        case 'models:rescan': void useServerStore.getState().loadModels(true); break
        case 'models:add-folder': void useServerStore.getState().addModelDir(); break
      }
    })

    return () => {
      offServer()
      offDownloads()
      offBench()
      offCoding()
      offMenu()
    }
  }, [init])

  // Every link in the app goes to the reading pane. The main process refuses a
  // remote navigation anyway; this is what makes the refusal useful rather than
  // just a dead click.
  useEffect(() => {
    const onClick = (event: MouseEvent): void => {
      const link = (event.target as HTMLElement | null)?.closest?.('a[href]')
      if (!link) return
      const href = link.getAttribute('href') ?? ''
      // Nothing in the app is a link to anywhere but the web. A relative or
      // file: link in model markdown would otherwise navigate the window, and
      // the main process would then have to be the only thing saying no.
      event.preventDefault()
      if (!isWebUrl(href)) return
      // The app's own links go where they say. Any other may be a model's.
      if (link.getAttribute('data-external') === 'true') void window.llama.reader.openExternal(new URL(href).href).catch(couldNot)
      else void window.llama.reader.open(new URL(href).href).then(setHeldLink, couldNot)
    }
    const couldNot = (err: Error): void => useServerStore.setState({ error: `The link could not be opened: ${err.message}` })
    // Capture, not bubble: a modal stops propagation on its own clicks before
    // they reach the document, so a link inside one would otherwise fall
    // through to the main process's refusal instead of being handled here.
    document.addEventListener('click', onClick, true)
    document.addEventListener('auxclick', onClick, true)
    return () => {
      document.removeEventListener('click', onClick, true)
      document.removeEventListener('auxclick', onClick, true)
    }
  }, [])

  // A reply is persisted when it finishes, so closing mid-generation would drop
  // whatever had streamed. Flush what is in flight before the window goes.
  useEffect(() => {
    const onUnload = (): void => {
      const chat = useChatStore.getState()
      chat.stopAll()
      void chat.flushInFlight()
    }
    window.addEventListener('beforeunload', onUnload)
    return () => window.removeEventListener('beforeunload', onUnload)
  }, [])

  return (
    <div className="flex h-full flex-col">
      <nav className="flex items-center gap-1 border-b border-edge bg-panel px-3 py-1.5">
        <TabButton active={tab === 'chat'} onClick={() => setTab('chat')}>
          Chat
        </TabButton>
        <TabButton active={tab === 'coding'} onClick={() => setTab('coding')}>
          Coding
          {codingWaits && (
            <span className="ml-1.5 rounded-full bg-accent px-1.5 text-[10px] text-ink">
              1<span className="sr-only"> task waiting for you</span>
            </span>
          )}
        </TabButton>
        <TabButton active={tab === 'server'} onClick={() => setTab('server')}>
          Server
        </TabButton>
        <TabButton active={tab === 'models'} onClick={() => setTab('models')}>
          Models
          {activeDownloads > 0 && (
            <span className="ml-1.5 rounded-full bg-accent px-1.5 text-[10px] text-ink">
              {activeDownloads}
              <span className="sr-only"> {activeDownloads === 1 ? 'download' : 'downloads'} running</span>
            </span>
          )}
        </TabButton>
        <TabButton active={tab === 'tuning'} onClick={() => setTab('tuning')}>
          Tuning
        </TabButton>

        <div className="ml-auto flex items-center gap-3 text-[11px] text-muted">
          {status?.phase === 'ready' && status.config?.modelPath && (
            <span className="max-w-[22rem] truncate" title={status.config.modelPath}>
              {fileName(status.config.modelPath)}
            </span>
          )}
          {status?.phase === 'ready' && status.router && <ModelPicker />}
          {vision && (
            <span
              title="This model can read images"
              className="rounded bg-violet-900/50 px-1.5 py-0.5 text-[10px] text-violet-200"
            >
              vision
            </span>
          )}
          <NetworkBadge />
          <StatusBadge live phase={status?.phase ?? 'stopped'} />
        </div>
      </nav>

      <ErasedBanner />
      <UpdateBanner />

      <main className="flex min-h-0 flex-1">
        <div className="min-w-0 flex-1">
        {tab === 'chat' ? (
          <Chat onConfigureTools={() => setShowTools(true)} />
        ) : tab === 'models' ? (
          <div className="flex h-full min-h-0">
            <InstalledModels />
            <div className="min-w-0 flex-1">
              <Downloads />
            </div>
          </div>
        ) : tab === 'tuning' ? (
          <Tuning />
        ) : tab === 'coding' ? (
          <Coding onHelp={() => setShowCodingHelp(true)} />
        ) : (
          <div className="flex h-full">
            <LaunchPanel />
            <div className="flex min-w-0 flex-1 flex-col">
              <div className="flex items-center gap-4 border-b border-edge px-4 py-2 text-xs text-muted">
                {status?.loadStage && <span className="text-amber-200">{status.loadStage}…</span>}
                {status?.phase === 'ready' && status.port && (
                  <span>
                    listening on <code className="text-slate-300">{status.lan ? 'every interface' : '127.0.0.1'}:{status.port}</code>
                  </span>
                )}
                {status?.pid && <span>pid {status.pid}</span>}
              </div>
              <LogPane />
            </div>
          </div>
        )}
        </div>
      </main>

      {showFlags && <FlagReference onClose={() => setShowFlags(false)} />}
      {showTools && <ToolSettings onClose={() => setShowTools(false)} />}
      {showSettings && <AppSettings onClose={() => setShowSettings(false)} />}
      {showAbout && <About onClose={() => setShowAbout(false)} />}
      {showCodingHelp && <CodingHelp onClose={() => setShowCodingHelp(false)} />}
      {heldLink && <HeldLinkDialog link={heldLink} onClose={() => setHeldLink(null)} />}
    </div>
  )
}

function TabButton({
  active,
  onClick,
  children
}: {
  active: boolean
  onClick: () => void
  children: React.ReactNode
}): React.JSX.Element {
  return (
    <button
      type="button"
      onClick={onClick}
      aria-current={active ? 'page' : undefined}
      className={`rounded px-3 py-1 text-xs font-medium transition-colors ${
        active ? 'bg-ink text-slate-100' : 'text-muted hover:text-slate-200'
      }`}
    >
      {children}
    </button>
  )
}

/**
 * In router mode, which model chat and coding send their requests to. Each
 * is listed with what the router is doing with it; picking one that is not
 * loaded loads it on the next request, and may unload another.
 */
function ModelPicker(): React.JSX.Element | null {
  const models = useServerStore((s) => s.status?.router?.models ?? null)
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
      title="The model chat and coding use. One that is not loaded is loaded on the next request. An embedding model is not listed."
      className="max-w-[22rem] rounded border border-edge bg-ink px-1.5 py-0.5 text-[11px] text-slate-200"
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
