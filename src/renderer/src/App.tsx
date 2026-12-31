import { useEffect, useState } from 'react'
import { LaunchPanel } from './views/LaunchPanel.js'
import { LogPane } from './views/LogPane.js'
import { Chat } from './views/Chat.js'
import { DownloadJobs, Downloads } from './views/Downloads.js'
import { Tuning } from './views/Tuning.js'
import { Coding } from './views/Coding.js'
import { Setup } from './views/Setup.js'
import { subscribeToMain, useServerStore } from './state/serverStore.js'
import { useChatStore } from './state/chatStore.js'
import { subscribeToDownloads, useDownloadStore } from './state/downloadStore.js'
import { subscribeToBench } from './state/benchStore.js'
import { subscribeToDocuments } from './state/documentsStore.js'
import { useSetupStore } from './state/setupStore.js'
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

type Tab = 'chat' | 'server' | 'models' | 'tuning' | 'coding' | 'tools' | 'settings'

export default function App(): React.JSX.Element {
  const init = useServerStore((s) => s.init)
  const status = useServerStore((s) => s.status)
  const vision = useServerStore((s) => servedModel(s.status, s.activeModel)?.modalities?.vision ?? false)
  const setup = useSetupStore((s) => s.open)
  const [tab, setTab] = useState<Tab>('chat')
  const [showFlags, setShowFlags] = useState(false)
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
    void useSetupStore.getState().load()
    const offServer = subscribeToMain()
    const offDownloads = subscribeToDownloads()
    const offBench = subscribeToBench()
    const offCoding = subscribeToCoding()
    const offDocuments = subscribeToDocuments(() => void useChatStore.getState().loadTools(), () => import('./state/pdfReader.js'))

    // The menu does not act on the app directly; it asks the UI to do the same
    // things its buttons do, so there is one path to every action.
    const offMenu = window.llama.menu.onAction((action) => {
      // What it asks for is behind the setup. The help opens over it.
      if (useSetupStore.getState().open && !action.startsWith('help:')) useSetupStore.getState().leave()
      switch (action) {
        case 'tab:chat': setTab('chat'); break
        case 'tab:server': setTab('server'); break
        case 'tab:models': setTab('models'); break
        case 'tab:tuning': setTab('tuning'); break
        case 'tab:coding': setTab('coding'); break
        case 'help:flags': setShowFlags(true); break
        case 'help:coding': setShowCodingHelp(true); break
        case 'tools:configure': setTab('tools'); break
        case 'settings:open': setTab('settings'); break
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
      offDocuments()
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

  const dialogs = (
    <>
      {showFlags && <FlagReference onClose={() => setShowFlags(false)} />}
      {showAbout && <About onClose={() => setShowAbout(false)} />}
      {showCodingHelp && <CodingHelp onClose={() => setShowCodingHelp(false)} />}
      {heldLink && <HeldLinkDialog link={heldLink} onClose={() => setHeldLink(null)} />}
    </>
  )

  // Neither the app nor the setup, for the moment it takes to know which.
  if (setup === null) return <div className="h-full" />
  if (setup) {
    return (
      <div className="flex h-full flex-col">
        <ErasedBanner />
        <Setup onLeave={setTab} />
        {dialogs}
      </div>
    )
  }

  return (
    <div className="flex h-full">
      <nav aria-label="Main" className="flex w-44 shrink-0 flex-col gap-0.5 border-r border-edge bg-panel p-2">
        <p className="px-2.5 pb-2 pt-1 text-sm font-semibold">Lowerbeam</p>
        <NavButton active={tab === 'chat'} onClick={() => setTab('chat')}>
          Chat
        </NavButton>
        <NavButton active={tab === 'coding'} onClick={() => setTab('coding')}>
          <span className="flex-1">Work</span>
          {codingWaits && (
            <span className="rounded-full bg-accent px-1.5 text-[10px] text-on-accent">
              1<span className="sr-only"> task waiting for you</span>
            </span>
          )}
        </NavButton>
        <NavButton active={tab === 'server'} onClick={() => setTab('server')}>
          Server
        </NavButton>
        <NavButton active={tab === 'models'} onClick={() => setTab('models')}>
          <span className="flex-1">Models</span>
          {activeDownloads > 0 && (
            <span className="rounded-full bg-accent px-1.5 text-[10px] text-on-accent">
              {activeDownloads}
              <span className="sr-only"> {activeDownloads === 1 ? 'download' : 'downloads'} running</span>
            </span>
          )}
        </NavButton>
        <NavButton active={tab === 'tuning'} onClick={() => setTab('tuning')}>
          Tuning
        </NavButton>

        <div className="mt-auto flex flex-col gap-2 border-t border-edge px-1 pt-2 text-[11px] text-muted">
          {status?.phase === 'ready' && status.config?.modelPath && (
            <span className="truncate px-1.5" title={status.config.modelPath}>
              {fileName(status.config.modelPath)}
            </span>
          )}
          {status?.phase === 'ready' && status.router && <ModelPicker />}
          <div className="flex flex-wrap items-center gap-1.5">
            <StatusBadge live phase={status?.phase ?? 'stopped'} />
            {vision && (
              <span
                title="This model can read images"
                className="rounded bg-violet-900/50 px-1.5 py-0.5 text-[10px] text-violet-200"
              >
                vision
              </span>
            )}
            <NetworkBadge />
          </div>
          <button
            type="button"
            onClick={() => setTab('tools')}
            aria-current={tab === 'tools' ? 'page' : undefined}
            className={`rounded-md px-2 py-1 text-left text-xs hover:bg-hover hover:text-text ${tab === 'tools' ? 'bg-raised font-semibold text-text' : ''}`}
          >
            Tools
          </button>
          <button
            type="button"
            onClick={() => setTab('settings')}
            aria-current={tab === 'settings' ? 'page' : undefined}
            className={`rounded-md px-2 py-1 text-left text-xs hover:bg-hover hover:text-text ${tab === 'settings' ? 'bg-raised font-semibold text-text' : ''}`}
          >
            App settings
          </button>
        </div>
      </nav>

      <div className="flex min-w-0 flex-1 flex-col">
      <ErasedBanner />
      <UpdateBanner />

      <main className="flex min-h-0 flex-1">
        <div className="min-w-0 flex-1">
        {tab === 'chat' ? (
          <Chat onConfigureTools={() => setTab('tools')} />
        ) : tab === 'models' ? (
          <div className="flex h-full min-h-0 flex-col">
            <header className="border-b border-edge px-5 py-3">
              <h1 className="text-sm font-semibold">Models</h1>
              <p className="text-[11px] text-muted">What is on this machine, and what you can download</p>
            </header>
            <div className="min-h-0 flex-1 overflow-y-auto">
              <div className="grid border-b border-edge lg:grid-cols-2">
                <InstalledModels />
                <div className="border-t border-edge lg:border-l lg:border-t-0">
                  <DownloadJobs />
                </div>
              </div>
              <Downloads />
            </div>
          </div>
        ) : tab === 'tuning' ? (
          <Tuning />
        ) : tab === 'coding' ? (
          <Coding onHelp={() => setShowCodingHelp(true)} />
        ) : tab === 'tools' ? (
          <ToolSettings onMemory={() => setTab('settings')} />
        ) : tab === 'settings' ? (
          <AppSettings />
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

      {dialogs}
      </div>
    </div>
  )
}

function NavButton({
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
      className={`flex items-center rounded-md px-2.5 py-1.5 text-left text-[13px] transition-colors ${
        active ? 'bg-raised font-semibold text-text' : 'text-muted hover:bg-hover hover:text-text'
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
      className="w-full min-w-0 rounded border border-edge bg-ink px-1.5 py-0.5 text-[11px] text-slate-200"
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
