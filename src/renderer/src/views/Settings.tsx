import { useEffect, useRef, useState } from 'react'
import { EFFORTS, type Effort } from '@shared/effort.js'
import type { LookChoice } from '@shared/shortcuts.js'
import type { ThemeChoice } from '@shared/theme.js'
import { About } from '../components/About.js'
import { AppData } from '../components/AppData.js'
import { gb } from '../components/Dictate.js'
import { LocalApi } from '../components/LocalApi.js'
import { MemoryNotes } from '../components/MemoryNotes.js'
import { BUTTON, Choice, Page, Problem, ROWS, Row, Section, Toggle } from '../components/page.js'
import { useDictationStore } from '../state/dictationStore.js'
import { useEffortStore } from '../state/effortStore.js'
import { useFrameStore } from '../state/frameStore.js'
import { useSetupStore } from '../state/setupStore.js'
import { applyTheme } from '../theme.js'

/** A section that other places lead to. */
export type SettingsPart = 'memory' | 'about'

/** The choices for the app itself. Those of a model are on its page, and those of a chat in the chat. */
export function Settings({ at }: { at: SettingsPart | null }): React.JSX.Element {
  const part = useRef<HTMLDivElement>(null)
  useEffect(() => {
    part.current?.scrollIntoView()
  }, [])
  return (
    <Page title="Settings" narrow>
      <Appearance />
      <Chat />
      <Network />
      <LocalApi />
      <div ref={at === 'memory' ? part : null}><MemoryNotes /></div>
      <AppData />
      <div ref={at === 'about' ? part : null}><About /></div>
      <Section title="Setup">
        <div className={ROWS}>
          <Row label="First-run setup"><button type="button" onClick={() => void useSetupStore.getState().again()} className={BUTTON}>Run again</button></Row>
        </div>
      </Section>
    </Page>
  )
}

const THEMES: [ThemeChoice, string][] = [['system', 'System'], ['dark', 'Dark'], ['light', 'Light']]
const STYLES: [LookChoice, string][] = [['auto', 'Automatic'], ['windows', 'Windows'], ['gnome', 'GNOME'], ['kde', 'KDE'], ['neutral', 'Minimal']]

const said = (err: unknown): string => (err instanceof Error ? err.message : String(err))

function Appearance(): React.JSX.Element {
  const [theme, setTheme] = useState<ThemeChoice>('system')
  const [error, setError] = useState('')
  const style = useFrameStore((s) => s.frame?.chosen ?? 'auto')
  useEffect(() => void window.llama.settings.theme().then(setTheme).catch((err: unknown) => setError(said(err))), [])

  const paint = (choice: ThemeChoice): void => {
    setTheme(choice)
    applyTheme(choice)
  }
  const chooseTheme = (choice: ThemeChoice): void => {
    // Paint first: the page should not wait for the shell to save the choice.
    paint(choice)
    setError('')
    void window.llama.settings.setTheme(choice).then(paint).catch((err: unknown) => setError(said(err)))
  }
  const chooseStyle = (choice: LookChoice): void => {
    setError('')
    void useFrameStore.getState().choose(choice).catch((err: unknown) => setError(said(err)))
  }
  return (
    <Section title="Appearance">
      <div className="flex flex-col gap-2">
        {error && <Problem onDismiss={() => setError('')}>{error}</Problem>}
        <div className={ROWS}>
          <Row label="Theme"><Choice label="Theme" value={theme} options={THEMES} onChange={chooseTheme} /></Row>
          <Row label="Style" title="Automatic is the look of your desktop"><Choice label="Style" value={style} options={STYLES} onChange={chooseStyle} /></Row>
        </div>
      </div>
    </Section>
  )
}

function Chat(): React.JSX.Element {
  const view = useDictationStore((s) => s.view)
  const error = useDictationStore((s) => s.error)
  const { load, download, cancelDownload, remove } = useDictationStore.getState()
  useEffect(() => void load(), [load])
  const [startLast, setStartLast] = useState(true)
  const [problem, setProblem] = useState('')
  useEffect(() => void window.llama.settings.startLast().then(setStartLast).catch((err: unknown) => setProblem(said(err))), [])
  const chooseStart = (next: boolean): void => {
    setStartLast(next)
    setProblem('')
    void window.llama.settings.setStartLast(next).then(setStartLast).catch((err: unknown) => {
      setStartLast(!next)
      setProblem(said(err))
    })
  }
  const [label, act] = view?.downloading ? ['Cancel', cancelDownload] : view?.ready ? ['Delete', () => void remove()] : ['Download', () => void download()]
  const state = view && (view.ready ? `${view.model} · ${gb(view.size)}` : view.downloading ? `${gb(view.received)} of ${gb(view.size)}` : `Talk instead of typing · ${gb(view.size)}`)
  return (
    <Section title="Chat">
      <div className={ROWS}>
        <Row label="Start last model on launch" hint={problem && <span role="alert" className="text-rose-300">{problem}</span>}>
          <Toggle on={startLast} label="Start last model on launch" onChange={chooseStart} />
        </Row>
        <EffortRow />
        <Row label="Dictation" hint={error ? <span role="alert" className="text-rose-300">{error}</span> : state ?? 'Talk instead of typing'}>
          {view && <button type="button" onClick={act} className={BUTTON}>{label}<span className="sr-only"> the speech model</span></button>}
        </Row>
      </div>
    </Section>
  )
}

function EffortRow(): React.JSX.Element {
  const effort = useEffortStore((s) => s.effort)
  const { load, choose } = useEffortStore.getState()
  const [error, setError] = useState('')
  useEffect(() => void load().catch((err: unknown) => setError(said(err))), [load])
  const pick = (next: Effort): void => {
    setError('')
    void choose(next).catch((err: unknown) => setError(said(err)))
  }
  return (
    <Row label="Reasoning effort" title="How much a model thinks before it answers" hint={error && <span role="alert" className="text-rose-300">{error}</span>}>
      <Choice label="Reasoning effort" value={effort} options={EFFORTS} onChange={pick} />
    </Row>
  )
}

function Network(): React.JSX.Element {
  const [offline, setOffline] = useState(false)
  const [error, setError] = useState('')
  useEffect(() => {
    void window.llama.network.get().then((view) => setOffline(view.offline)).catch((err: unknown) => setError(said(err)))
    return window.llama.network.onChanged((view) => setOffline(view.offline))
  }, [])
  const choose = (next: boolean): void => {
    setOffline(next)
    setError('')
    void window.llama.network.setOffline(next).then((view) => setOffline(view.offline)).catch((err: unknown) => setError(said(err)))
  }
  return (
    <Section title="Network">
      <div className={ROWS}>
        {/* What it does not stop has to be said here: the badge in the title bar has no room for it. */}
        <Row
          label="Offline"
          hint={error ? <span role="alert" className="text-rose-300">{error}</span> : 'Links you open, commands you allow and MCP servers outside the sandbox can still go online.'}
          title="Stops update checks, downloads, web search, pages a model fetches, and MCP servers on the web or in the sandbox"
        >
          <Toggle on={offline} label="Offline" onChange={choose} />
        </Row>
      </div>
    </Section>
  )
}
