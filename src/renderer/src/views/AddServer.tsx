import { useState, type ReactNode } from 'react'
import type { McpSandbox, McpServerConfig } from '@shared/types.js'
import { slug, splitCommand } from '@shared/command.js'
import { isWebServer, parseEnvLines } from '@shared/mcpEnv.js'
import { hostOf } from '@shared/url.js'
import { Access, type SandboxProbe } from '../components/mcpServer.js'
import { BUTTON, CARD, INPUT, PRIMARY, Page, Problem } from '../components/page.js'
import type { Mcp } from '../state/useMcp.js'

/** A new MCP server: a command on this computer, or an address on the web. */
export function AddServer({ box, mcp, onAdd, onBack }: {
  box: SandboxProbe | null
  mcp: Mcp
  onAdd: (config: McpServerConfig) => Promise<void>
  onBack: () => void
}): React.JSX.Element {
  const [name, setName] = useState('')
  const [command, setCommand] = useState('')
  const [envText, setEnvText] = useState('')
  const [problem, setProblem] = useState('')
  // In the sandbox wherever there is one, even when it does not work now: to
  // run a server outside it is for the person to choose.
  const [sandbox, setSandbox] = useState<McpSandbox | undefined>(box?.servers ? { folders: [], internet: false } : undefined)
  const web = isWebServer(command)

  const submit = (): void => {
    setProblem('')
    const [bin, ...args] = splitCommand(command)
    // An address may have a key in it, so only its host names the server.
    const called = name.trim() || (web && bin ? hostOf(bin) : (bin ?? ''))
    const id = slug(called)
    if (!bin) return setProblem('Enter the command that starts the server, or its web address.')
    if (!id) return setProblem('Give the server a name using letters or digits.')
    if (mcp.configs.some((c) => c.id === id)) return setProblem(`There is already a server called ${id}.`)
    const parsed = parseEnvLines(envText, web)
    if ('problem' in parsed) return setProblem(parsed.problem)
    const env = Object.keys(parsed.env).length ? { env: parsed.env } : {}
    void onAdd({ id, name: called, command: bin, args, ...env, enabled: true, ...(sandbox && !web ? { sandbox } : {}) })
  }

  return (
    <Page title="Add server" from={{ name: 'Tools', onOpen: onBack }}>
      {(problem || mcp.error) && <Problem>{problem || mcp.error}</Problem>}
      <div className={`${CARD} flex flex-col gap-3.5 p-3.5`}>
        <Labelled label="Command or web address">
          <input
            autoFocus
            value={command}
            onChange={(e) => setCommand(e.target.value)}
            onKeyDown={(e) => e.key === 'Enter' && submit()}
            placeholder="npx -y @modelcontextprotocol/server-filesystem"
            title="A command runs as typed. Put quotes around what has spaces in it."
            spellCheck={false}
            className={`${INPUT} font-mono`}
          />
        </Labelled>
        <Labelled label="Name">
          <input value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && submit()} placeholder="notes" title="Its tools are named after it, so keep it short" className={INPUT} />
        </Labelled>
        <Labelled label={`${web ? 'Headers' : 'Environment variables'}, one NAME=value per line`}>
          <textarea value={envText} onChange={(e) => setEnvText(e.target.value)} placeholder={web ? 'Authorization=Bearer …' : 'GITHUB_TOKEN=…'} rows={2} spellCheck={false} className={`${INPUT} h-auto py-1.5 font-mono`} />
        </Labelled>
      </div>
      {!web && <Access name={name.trim() || 'the server'} args={splitCommand(command).slice(1)} sandbox={sandbox} box={box} busy={mcp.busy} onChange={setSandbox} />}
      <div className="flex justify-end gap-2">
        <button type="button" onClick={onBack} className={BUTTON}>Cancel</button>
        <button type="button" disabled={mcp.busy} onClick={submit} className={PRIMARY}>Add and start</button>
      </div>
    </Page>
  )
}

function Labelled({ label, children }: { label: string; children: ReactNode }): React.JSX.Element {
  return <label className="flex flex-col gap-1.5 text-[13px] font-medium">{label}{children}</label>
}
