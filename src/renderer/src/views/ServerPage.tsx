import { useState } from 'react'
import type { McpServerConfig, McpServerState } from '@shared/types.js'
import { serverAsks, withServerPlace, withServerTool } from '@shared/chatTools.js'
import { INHERITED_ENV, envLines, isWebServer, parseEnvLines } from '@shared/mcpEnv.js'
import { Confirm } from '../components/Confirm.js'
import { Access, Places, ServerDot, serverWords, type SandboxProbe } from '../components/mcpServer.js'
import { BUTTON, Fold, INPUT, PRIMARY, Page, Problem, ROWS, Row, Section, TAG, Toggle } from '../components/page.js'
import type { Mcp } from '../state/useMcp.js'

/** One MCP server: how it is doing, what it can reach, and what it offers. */
export function ServerPage({ mcp, config, state, offline, box, onChange, onRemove, onBack }: {
  mcp: Mcp
  config: McpServerConfig
  state: McpServerState | undefined
  offline: boolean
  box: SandboxProbe | null
  onChange: (config: McpServerConfig) => Promise<boolean>
  onRemove: () => void
  onBack: () => void
}): React.JSX.Element {
  const [removing, setRemoving] = useState(false)
  const { busy } = mcp
  const web = isWebServer(config.command)
  const status = state?.status ?? 'stopped'
  const tools = status === 'ready' ? (state?.tools ?? []) : []
  const off = config.toolsOff ?? []
  const on = tools.filter((tool) => !off.includes(tool.label)).length
  const ask = serverAsks(config)
  const restart = async (): Promise<void> => {
    if (await onChange({ ...config, enabled: false })) await onChange(config)
  }

  return (
    <Page title={config.name} from={{ name: 'Tools', onOpen: onBack }}>
      {mcp.error && <Problem onDismiss={mcp.clearError}>{mcp.error}</Problem>}
      {state?.error && <Problem>{state.error}</Problem>}
      <div className={ROWS}>
        <Row label={<span className="flex items-center gap-2.5"><ServerDot status={status} /><span>{serverWords(config, state)}</span></span>}>
          {config.enabled && !(web && offline) && <button type="button" disabled={busy || status === 'starting' || status === 'downloading'} onClick={() => void restart()} className={BUTTON}>Restart</button>}
          <Toggle on={config.enabled} label={`Use ${config.name}`} disabled={busy} onChange={(enabled) => void onChange({ ...config, enabled })} />
        </Row>
        <Row label={web ? 'Address' : 'Command'} hint={<code className="break-all">{[config.command, ...config.args].join(' ')}</code>} />
        <Row label="Offered in" title="In Work, each run starts its own, and lends it the files the run works on">
          <Places config={config} disabled={busy} onPlace={(place, offered) => void onChange(withServerPlace(config, place, offered))} />
        </Row>
        {config.sandbox && state?.package && (
          <Version id={config.id} installed={state.package} enabled={config.enabled} busy={busy || status === 'downloading'} offline={offline} />
        )}
        <Env web={web} env={config.env} busy={busy} onSave={(env) => onChange({ ...config, env })} />
      </div>

      {!web && <Access name={config.name} args={config.args} sandbox={config.sandbox} box={box} busy={busy} onChange={(sandbox) => void onChange({ ...config, sandbox })} />}

      <Section title={tools.length && on < tools.length ? `Tools, ${on} of ${tools.length} on` : 'Tools'} aside={<span className={TAG} title={ask.why}>{ask.first ? 'Asks first' : 'Work does not ask'}</span>}>
        <div className={ROWS}>
          {tools.length === 0 && <p className="px-3.5 py-3 text-[13px] text-muted">{status === 'ready' ? 'It has none' : 'Shown while it runs'}</p>}
          {tools.map((tool) => (
            <Row key={tool.name} label={tool.label} hint={<span className="line-clamp-1">{tool.description}</span>} title={tool.description}>
              <Toggle on={!off.includes(tool.label)} label={tool.label} disabled={busy} onChange={(offered) => void onChange(withServerTool(config, tool.label, offered))} />
            </Row>
          ))}
        </div>
      </Section>

      {state && state.log.length > 0 && (
        <Fold title="Output"><pre className="max-h-60 overflow-auto whitespace-pre-wrap text-xs text-muted">{state.log.join('\n')}</pre></Fold>
      )}
      <div><button type="button" disabled={busy} onClick={() => setRemoving(true)} className={`${BUTTON} text-rose-300`}>Remove</button></div>
      {removing && (
        <Confirm title={`Remove ${config.name}?`} act="Remove" onAct={onRemove} onClose={() => setRemoving(false)}>
          {config.sandbox ? 'What it keeps in its own folder goes too. Your folders stay as they are.' : 'Its settings go. What it did stays.'}
        </Confirm>
      )}
    </Page>
  )
}

/** A server's own environment, or headers. Their values are shown only to whoever edits them. */
function Env({ web, env, busy, onSave }: { web: boolean; env: Record<string, string> | undefined; busy: boolean; onSave: (env: Record<string, string>) => Promise<boolean> }): React.JSX.Element {
  const [text, setText] = useState<string | null>(null)
  const [problem, setProblem] = useState('')
  const close = (): void => {
    setText(null)
    setProblem('')
  }
  const save = async (): Promise<void> => {
    const parsed = parseEnvLines(text ?? '', web)
    if ('problem' in parsed) return setProblem(parsed.problem)
    if (await onSave(parsed.env)) close()
  }
  const label = web ? 'Headers' : 'Environment variables'
  return (
    <div>
      <Row label={label} hint={Object.keys(env ?? {}).join(', ') || 'None of its own'} title={web ? 'Sent only to that address' : `It also gets ${INHERITED_ENV.join(', ')}`}>
        {text === null && <button type="button" disabled={busy} onClick={() => setText(envLines(env))} className={BUTTON}>Edit<span className="sr-only"> its {label.toLowerCase()}</span></button>}
      </Row>
      {text !== null && (
        <div className="px-3.5 pb-3">
          <textarea
            aria-label={`${label}, one NAME=value per line`}
            autoFocus
            value={text}
            onChange={(e) => setText(e.target.value)}
            placeholder={web ? 'Authorization=Bearer …' : 'GITHUB_TOKEN=…'}
            rows={3}
            spellCheck={false}
            className={`${INPUT} block h-auto w-full py-1.5 font-mono`}
          />
          {problem && <p role="alert" className="mt-1 text-xs text-rose-300">{problem}</p>}
          <div className="mt-2 flex justify-end gap-2">
            <button type="button" onClick={close} className={BUTTON}>Cancel</button>
            <button type="button" disabled={busy} onClick={() => void save()} className={PRIMARY}>Save and restart</button>
          </div>
        </div>
      )}
    </div>
  )
}

/** The one version a downloaded server keeps to, and the way to a newer one. */
function Version({ id, installed, enabled, busy, offline }: {
  id: string
  installed: { name: string; version: string }
  enabled: boolean
  busy: boolean
  offline: boolean
}): React.JSX.Element {
  const [step, setStep] = useState<'idle' | 'checking' | 'current' | 'updating'>('idle')
  const [found, setFound] = useState<string | null>(null)
  const [problem, setProblem] = useState('')
  const working = step === 'checking' || step === 'updating'

  const run = async (during: 'checking' | 'updating', work: () => Promise<'idle' | 'current'>): Promise<void> => {
    setStep(during)
    setProblem('')
    try {
      setStep(await work())
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e))
      setStep('idle')
    }
  }
  const check = (): Promise<void> =>
    run('checking', async () => {
      const newer = await window.llama.mcp.checkUpdate(id)
      setFound(newer)
      return newer ? 'idle' : 'current'
    })
  const update = (version: string): Promise<void> =>
    run('updating', async () => {
      await window.llama.mcp.update(id, version)
      setFound(null)
      return 'idle'
    })
  const why = offline ? 'Switch Offline off first' : found && !enabled ? 'Switch the server on first' : undefined
  const says = problem ? <span role="alert" className="text-rose-300">{problem}</span> : found ? `${installed.version} · ${found} is available` : step === 'current' ? `${installed.version} · Up to date` : installed.version
  return (
    <Row label="Version" hint={says} title={installed.name}>
      <button type="button" disabled={busy || working || Boolean(why)} title={why} onClick={() => void (found ? update(found) : check())} className={BUTTON}>
        {step === 'updating' ? 'Downloading…' : step === 'checking' ? 'Checking…' : found ? 'Update' : 'Check for update'}
      </button>
    </Row>
  )
}
