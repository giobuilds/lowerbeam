import { useCallback, useEffect, useState } from 'react'
import { LaunchPanel } from './views/LaunchPanel.js'
import { LogPane } from './views/LogPane.js'
import { Chat } from './views/Chat.js'
import { DownloadJobs, Downloads } from './views/Downloads.js'
import { Tuning } from './views/Tuning.js'
import { Coding } from './views/Coding.js'
import { Setup } from './views/Setup.js'
import { subscribeToMain, useServerStore } from './state/serverStore.js'
import { useChatStore } from './state/chatStore.js'
import { subscribeToDownloads } from './state/downloadStore.js'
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
import { subscribeToCoding } from './state/codingStore.js'
import { isWebUrl } from '@shared/url.js'
import { shortcut, type Act } from '@shared/shortcuts.js'
import { AppMenu } from './components/AppMenu.js'
import { NetworkBadge } from './components/NetworkBadge.js'
import { Sidebar, type Tab } from './components/Sidebar.js'
import { TitleBar, useFrame } from './components/TitleBar.js'
import { InstalledModels } from './components/InstalledModels.js'

export default function App(): React.JSX.Element {
  const init = useServerStore((s) => s.init)
  const status = useServerStore((s) => s.status)
  const setup = useSetupStore((s) => s.open)
  const [tab, setTab] = useState<Tab>('chat')
  const [back, setBack] = useState<'chat' | 'coding'>('chat')
  if ((tab === 'chat' || tab === 'coding') && tab !== back) setBack(tab)
  const [showFlags, setShowFlags] = useState(false)
  const [showAbout, setShowAbout] = useState(false)
  const [showCodingHelp, setShowCodingHelp] = useState(false)
  const [heldLink, setHeldLink] = useState<HeldLink | null>(null)
  const [column, setColumn] = useState(true)
  const frame = useFrame()

  useEffect(() => {
    void init()
    void useSetupStore.getState().load()
    const offServer = subscribeToMain()
    const offDownloads = subscribeToDownloads()
    const offBench = subscribeToBench()
    const offCoding = subscribeToCoding()
    const offDocuments = subscribeToDocuments(() => void useChatStore.getState().loadTools(), () => import('./state/pdfReader.js'))

    return () => {
      offServer()
      offDownloads()
      offBench()
      offCoding()
      offDocuments()
    }
  }, [init])

  // The menu and the keyboard ask here, for the same things the buttons do.
  const act = useCallback((action: Act): void => {
    // What the page does is behind the setup. The help opens over it.
    if (/^(chat|tab|server|models):/.test(action) && useSetupStore.getState().open) useSetupStore.getState().leave()
    switch (action) {
      case 'tab:chat': setTab('chat'); break
      case 'tab:server': setTab('server'); break
      case 'tab:models': setTab('models'); break
      case 'tab:tuning': setTab('tuning'); break
      case 'tab:coding': setTab('coding'); break
      case 'tab:settings': setTab('settings'); break
      case 'help:flags': setShowFlags(true); break
      case 'help:about': setShowAbout(true); break
      case 'setup:again': void useSetupStore.getState().again(); break
      case 'chat:new':
        setTab('chat')
        void useChatStore.getState().create()
        break
      case 'server:start': void useServerStore.getState().start(); break
      case 'server:stop': void useServerStore.getState().stop(); break
      case 'models:rescan': void useServerStore.getState().loadModels(true); break
      default: void window.llama.frame.act(action).catch((err: Error) => useServerStore.setState({ error: err.message }))
    }
  }, [])

  useEffect(() => {
    const onKey = (event: KeyboardEvent): void => {
      // Something nearer to the cursor has already used it.
      const action = event.defaultPrevented ? null : shortcut(event)
      if (!action) return
      event.preventDefault()
      if (!event.repeat || action.startsWith('view:zoom')) act(action)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [act])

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

  // Nothing yet, for the moment it takes to know which desktop this is, and whether the setup comes first.
  if (!frame) return <div className="h-full" />
  const bar = !frame.fullscreen && (
    <TitleBar frame={frame} setup={setup !== false} tab={tab} back={back} column={column} onColumn={setColumn} onOpen={setTab} onAct={act} />
  )
  if (setup === null) return <div className="h-full">{bar}</div>
  if (setup) {
    return (
      <div className="flex h-full flex-col">
        {bar}
        <ErasedBanner />
        <Setup onLeave={setTab} />
        {dialogs}
      </div>
    )
  }

  return (
    <div className="flex h-full flex-col">
      {bar}
      <div className="flex min-h-0 flex-1">
      {/* In full screen there is no bar to bring it back from. */}
      {(column || !bar) && <Sidebar tab={tab} back={back} modes={!bar || frame.look !== 'gnome'} foot={!bar && <><NetworkBadge /><AppMenu icon="more" onAct={act} /></>} onOpen={setTab} />}

      <div className="flex min-w-0 flex-1 flex-col">
      <ErasedBanner />
      <UpdateBanner />

      <main className="flex min-h-0 flex-1">
        <div className="min-w-0 flex-1">
        {tab === 'chat' ? (
          <Chat onConfigureTools={() => setTab('tools')} onOpenServer={() => setTab('server')} onOpenModels={() => setTab('models')} />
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
          <Coding onHelp={() => setShowCodingHelp(true)} onOpenServer={() => setTab('server')} onOpenModels={() => setTab('models')} />
        ) : tab === 'tools' ? (
          <ToolSettings onMemory={() => setTab('settings')} />
        ) : tab === 'settings' ? (
          <AppSettings />
        ) : (
          <div className="flex h-full">
            <LaunchPanel onFlags={() => setShowFlags(true)} />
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
    </div>
  )
}
