import { useEffect, useState } from 'react'
import type { LocalApiSettings } from '@shared/types.js'
import { useServerStore } from '../state/serverStore.js'
import { INPUT, LINK, Problem, ROWS, Row, Section, Toggle } from './page.js'

/**
 * The server as an API for other programs: a port that stays the same across
 * launches, a key, and the local network only with that key. Settings apply
 * from the next launch; while a server runs, its URLs and key can be copied.
 */
export function LocalApi(): React.JSX.Element {
  const status = useServerStore((s) => s.status)
  const [api, setApi] = useState<LocalApiSettings>({ port: null, apiKey: '', lan: false })
  // Before that, the rows are there already, so that nothing below them moves.
  const [loaded, setLoaded] = useState(false)
  const [portText, setPortText] = useState('')
  const [showKey, setShowKey] = useState(false)
  const [lanIps, setLanIps] = useState<string[]>([])
  const [problem, setProblem] = useState('')
  const [copied, setCopied] = useState<string | null>(null)

  useEffect(() => {
    void window.llama.localApi.get().then((a) => {
      setApi(a)
      setPortText(a.port ? String(a.port) : '')
      setLoaded(true)
    })
    void window.llama.localApi.lanAddresses().then(setLanIps)
  }, [])

  const save = async (patch: Partial<LocalApiSettings>): Promise<void> => {
    try {
      setApi(await window.llama.localApi.set({ ...api, ...patch }))
      setProblem('')
    } catch (err) {
      setProblem((err as Error).message)
    }
  }
  const commitPort = (): void => {
    const text = portText.trim()
    if (!text) return void save({ port: null })
    const n = Number(text)
    if (!Number.isInteger(n) || n < 1024 || n > 65535) return setProblem('The port is a number from 1024 to 65535.')
    void save({ port: n })
  }
  const generate = (): void => {
    const bytes = crypto.getRandomValues(new Uint8Array(24))
    void save({ apiKey: Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('') })
  }
  const copy = (label: string, text: string): React.JSX.Element => (
    <button
      type="button"
      className={LINK}
      onClick={() => void navigator.clipboard.writeText(text).then(() => {
        setCopied(label)
        setTimeout(() => setCopied(null), 1500)
      })}
    >
      {copied === label ? 'Copied' : 'Copy'}
    </button>
  )

  const running = status?.phase === 'ready' && status.port ? status : null
  const urls = running ? [`http://127.0.0.1:${running.port}/v1`, ...(running.lan ? lanIps.map((ip) => `http://${ip}:${running.port}/v1`) : [])] : []
  // With no port and no key set, the running server's key was made at launch.
  const keyChanged = api.apiKey ? api.apiKey !== running?.apiKey : api.port !== null && !!running?.apiKey
  const pending = running && ((api.port !== null && api.port !== running.port) || keyChanged || api.lan !== running.lan)

  return (
    <Section title="Local API" aside={pending ? <span role="status" className="text-xs text-amber-200">Changes apply when a model starts</span> : <span className="text-xs text-muted">For other programs</span>}>
      <div className="flex flex-col gap-2">
        {problem && <Problem onDismiss={() => setProblem('')}>{problem}</Problem>}
        <div className={ROWS}>
          {urls.map((url) => <Row key={url} label={<code className="font-normal">{url}</code>}>{copy(url, url)}</Row>)}
          {running?.apiKey && <Row label="Key of this start">{copy('key', running.apiKey)}</Row>}
          {running && <Row label={<a href={`http://127.0.0.1:${running.port}`} className="text-accent hover:underline">Open llama.cpp’s own page</a>} />}
          <Row label="Port">
            <input
              aria-label="Port"
              type="number"
              min={1024}
              max={65535}
              placeholder="Automatic"
              value={portText}
              disabled={!loaded}
              onChange={(e) => setPortText(e.target.value)}
              onBlur={commitPort}
              onKeyDown={(e) => e.key === 'Enter' && commitPort()}
              className={`${INPUT} w-28`}
            />
          </Row>
          <Row label="API key" hint={!api.apiKey && api.port !== null ? <span className="text-amber-200">Without one, any program on this computer can use it.</span> : null}>
            {api.apiKey
              ? (
                <>
                  <button type="button" onClick={() => setShowKey(!showKey)} className={LINK}>{showKey ? 'Hide' : 'Show'}</button>
                  <button type="button" onClick={() => void save({ apiKey: '', lan: false })} className={LINK}>Clear</button>
                </>
              )
              : <button type="button" disabled={!loaded} onClick={generate} className={LINK}>Make one</button>}
            <input
              aria-label="API key"
              type={showKey ? 'text' : 'password'}
              value={api.apiKey}
              disabled={!loaded}
              placeholder={api.port === null ? 'Automatic' : 'None'}
              spellCheck={false}
              onChange={(e) => setApi({ ...api, apiKey: e.target.value })}
              onBlur={() => void save({ apiKey: api.apiKey.trim(), lan: api.apiKey.trim() ? api.lan : false })}
              className={`${INPUT} w-44 ${api.apiKey ? 'font-mono' : ''}`}
            />
          </Row>
          <Row label="Also on the local network" hint={api.apiKey ? null : 'Needs a key.'}>
            <Toggle on={api.lan} label="Also on the local network" disabled={!api.apiKey} onChange={(lan) => void save({ lan })} />
          </Row>
        </div>
        {running?.router && <p className="text-xs text-muted" title={running.router.models.map((m) => m.id).join('\n')}>A request names the model, such as <code>{running.router.models[0]?.id}</code>.</p>}
      </div>
    </Section>
  )
}
