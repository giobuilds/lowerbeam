import { useCallback, useEffect, useState } from 'react'
import { Chat } from './views/Chat.js'
import { Models } from './views/Models.js'
import { Coding } from './views/Coding.js'
import { Settings, type SettingsPart } from './views/Settings.js'
import { Setup } from './views/Setup.js'
import { subscribeToMain, useServerStore } from './state/serverStore.js'
import { useChatStore } from './state/chatStore.js'
import { subscribeToDownloads } from './state/downloadStore.js'
import { subscribeToBench } from './state/benchStore.js'
import { subscribeToDocuments } from './state/documentsStore.js'
import { useFrame } from './state/frameStore.js'
import { useSetupStore } from './state/setupStore.js'
import { FlagReference } from './components/FlagReference.js'
import type { HeldLink } from '@shared/types.js'
import { HeldLinkDialog } from './components/HeldLinkDialog.js'
import { ToolSettings } from './components/ToolSettings.js'
import { CodingHelp } from './components/CodingHelp.js'
import { ErasedBanner } from './components/ErasedBanner.js'
import { UpdateBanner } from './components/UpdateBanner.js'
import { subscribeToCoding } from './state/codingStore.js'
import { isWebUrl } from '@shared/url.js'
import { shortcut, type Act } from '@shared/shortcuts.js'
import { AppMenu } from './components/AppMenu.js'
import { NetworkBadge } from './components/NetworkBadge.js'
import { Sidebar, type Tab } from './components/Sidebar.js'
import { TitleBar } from './components/TitleBar.js'

export default function App(): React.JSX.Element {
  const init = useServerStore((s) => s.init)
  const setup = useSetupStore((s) => s.open)
  const [tab, setTab] = useState<Tab>('chat')
  // A page starts anew each time it is opened, at the part that was asked for.
  const [visit, setVisit] = useState<{ count: number; at: 'log' | SettingsPart | null }>({ count: 0, at: null })
  const open = useCallback((to: Tab, at: 'log' | SettingsPart | null = null): void => {
    setVisit(({ count }) => ({ count: count + 1, at }))
    setTab(to)
  }, [])
  const [back, setBack] = useState<'chat' | 'coding'>('chat')
  if ((tab === 'chat' || tab === 'coding') && tab !== back) setBack(tab)
  const [showFlags, setShowFlags] = useState(false)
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
    if (/^(chat|tab|server|models|help:about)/.test(action) && useSetupStore.getState().open) useSetupStore.getState().leave()
    switch (action) {
      case 'tab:chat': open('chat'); break
      case 'tab:coding': open('coding'); break
      case 'tab:models': open('models'); break
      case 'tab:tools': open('tools'); break
      case 'tab:settings': open('settings'); break
      case 'help:flags': setShowFlags(true); break
      case 'help:about': open('settings', 'about'); break
      case 'setup:again': void useSetupStore.getState().again(); break
      case 'chat:new':
        open('chat')
        void useChatStore.getState().create()
        break
      case 'server:start': void useServerStore.getState().start(); break
      case 'server:stop': void useServerStore.getState().stop(); break
      case 'models:rescan': void useServerStore.getState().loadModels(true); break
      default: void window.llama.frame.act(action).catch((err: Error) => useServerStore.setState({ error: err.message }))
    }
  }, [open])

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
      {showCodingHelp && <CodingHelp onClose={() => setShowCodingHelp(false)} />}
      {heldLink && <HeldLinkDialog link={heldLink} onClose={() => setHeldLink(null)} />}
    </>
  )

  // Nothing yet, for the moment it takes to know which desktop this is, and whether the setup comes first.
  if (!frame) return <div className="h-full" />
  const bar = !frame.fullscreen && (
    <TitleBar frame={frame} setup={setup !== false} tab={tab} back={back} column={column} onColumn={setColumn} onOpen={open} onAct={act} />
  )
  if (setup === null) return <div className="h-full">{bar}</div>
  if (setup) {
    return (
      <div className="flex h-full flex-col">
        {bar}
        <ErasedBanner />
        <Setup onLeave={open} />
        {dialogs}
      </div>
    )
  }

  return (
    <div className="flex h-full flex-col">
      {bar}
      <div className="flex min-h-0 flex-1">
      {/* In full screen there is no bar to bring it back from. */}
      {(column || !bar) && <Sidebar tab={tab} back={back} modes={!bar || frame.look !== 'gnome'} foot={!bar && <><NetworkBadge /><AppMenu icon="more" onAct={act} /></>} onOpen={open} />}

      <div className="flex min-w-0 flex-1 flex-col">
      <ErasedBanner />
      <UpdateBanner />

      <main className="flex min-h-0 flex-1">
        <div className="min-w-0 flex-1">
        {tab === 'chat' ? (
          <Chat onConfigureTools={() => open('tools')} onOpenLog={() => open('models', 'log')} onOpenModels={() => open('models')} />
        ) : tab === 'models' ? (
          <Models key={visit.count} log={visit.at === 'log'} onFlags={() => setShowFlags(true)} />
        ) : tab === 'coding' ? (
          <Coding onHelp={() => setShowCodingHelp(true)} onOpenLog={() => open('models', 'log')} onOpenModels={() => open('models')} />
        ) : tab === 'tools' ? (
          <ToolSettings onMemory={() => open('settings', 'memory')} />
        ) : (
          <Settings key={visit.count} at={visit.at === 'log' ? null : visit.at} />
        )}
        </div>
      </main>

      {dialogs}
      </div>
      </div>
    </div>
  )
}
