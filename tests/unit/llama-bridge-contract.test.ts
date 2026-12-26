import assert from 'node:assert/strict'
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import {
  SHELL_INFO_COMMAND,
  bridgeCommand,
  bridgeEvent,
  unwrapBridge,
  type LlamaGuiApi,
  type ShellInfo
} from '../../src/shared/llamaApi.js'
import { createLlamaMock } from '../../src/renderer/src/tauri/llamaMock.js'
import { createTauriLlama, type BridgeTransport } from '../../src/renderer/src/tauri/llamaTauri.js'
import { chooseLlamaBridge } from '../../src/renderer/src/tauri/installBridge.js'

let n = 0
const ok = (m: string): void => {
  n++
  console.log('  ok', m)
}

function repoRoot(): string {
  let dir = dirname(fileURLToPath(import.meta.url))
  for (let i = 0; i < 8; i++) {
    if (existsSync(join(dir, 'package.json')) && existsSync(join(dir, 'src/shared/llamaApi.ts'))) return dir
    dir = dirname(dir)
  }
  throw new Error('repo root not found')
}

const root = repoRoot()

/** Methods declared on `interface LlamaGuiApi`, as `group.method`. */
function interfaceMethods(src: string): Set<string> {
  const start = src.indexOf('export interface LlamaGuiApi')
  assert.notEqual(start, -1, 'LlamaGuiApi interface missing')
  let i = src.indexOf('{', start)
  assert.notEqual(i, -1)
  let brace = 0
  let paren = 0
  let group: string | null = null
  const methods = new Set<string>()
  while (i < src.length) {
    const c = src[i] ?? ''
    const next = src[i + 1]
    if (c === '/' && next === '/') {
      const end = src.indexOf('\n', i)
      i = end < 0 ? src.length : end
      continue
    }
    if (c === '/' && next === '*') {
      const end = src.indexOf('*/', i + 2)
      i = end < 0 ? src.length : end + 2
      continue
    }
    if (c === "'" || c === '"' || c === '`') {
      const quote = c
      i++
      while (i < src.length && src[i] !== quote) {
        if (src[i] === '\\') i++
        i++
      }
      i++
      continue
    }
    if (c === '(') {
      paren++
      i++
      continue
    }
    if (c === ')') {
      paren--
      i++
      continue
    }
    if (paren === 0 && c === '{') {
      brace++
      i++
      continue
    }
    if (paren === 0 && c === '}') {
      brace--
      if (brace === 1) group = null
      if (brace === 0) break
      i++
      continue
    }
    if (paren === 0 && (brace === 1 || brace === 2) && /[A-Za-z_]/.test(c)) {
      const matched = /^[A-Za-z_][A-Za-z0-9_]*/.exec(src.slice(i))
      if (!matched) {
        i++
        continue
      }
      const name = matched[0] ?? ''
      let j = i + name.length
      while (src[j] === ' ' || src[j] === '\n' || src[j] === '\t' || src[j] === '\r') j++
      if (brace === 1 && src[j] === ':') {
        let k = j + 1
        while (src[k] === ' ' || src[k] === '\n' || src[k] === '\t' || src[k] === '\r') k++
        if (src[k] === '{') group = name
      } else if (brace === 2 && group && (src[j] === ':' || src[j] === '(')) {
        methods.add(`${group}.${name}`)
      }
      i = j
      continue
    }
    i++
  }
  return methods
}

function maskNonCode(src: string): string {
  let out = ''
  let i = 0
  while (i < src.length) {
    const c = src[i] ?? ''
    const next = src[i + 1]
    if (c === '/' && next === '/') {
      const end = src.indexOf('\n', i)
      const stop = end < 0 ? src.length : end
      out += ' '.repeat(stop - i)
      i = stop
      continue
    }
    if (c === '/' && next === '*') {
      const end = src.indexOf('*/', i + 2)
      const stop = end < 0 ? src.length : end + 2
      out += ' '.repeat(stop - i)
      i = stop
      continue
    }
    if (c === "'" || c === '"' || c === '`') {
      const quote = c
      const start = i
      i++
      while (i < src.length) {
        if (src[i] === '\\') {
          i += 2
          continue
        }
        if (src[i] === quote) {
          i++
          break
        }
        i++
      }
      out += ' '.repeat(i - start)
      continue
    }
    out += c
    i++
  }
  return out
}

/** `window.llama.group.method` calls, including a line break between the dots. */
function llamaCalls(src: string): Set<string> {
  const text = maskNonCode(src)
  const found = new Set<string>()
  const re = /window\.llama((?:\s*\??\.\s*[A-Za-z_][A-Za-z0-9_]*)+)/g
  for (const match of text.matchAll(re)) {
    const parts = [...(match[1] ?? '').matchAll(/\??\.\s*([A-Za-z_][A-Za-z0-9_]*)/g)].map((m) => m[1] ?? '')
    if (parts.length >= 2 && parts[0] && parts[1]) found.add(`${parts[0]}.${parts[1]}`)
  }
  return found
}

function walk(dir: string, out: string[] = []): string[] {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) walk(path, out)
    else if (name.endsWith('.ts') || name.endsWith('.tsx')) out.push(path)
  }
  return out
}

function methodsOf(api: LlamaGuiApi): Set<string> {
  const out = new Set<string>()
  const groups = api as unknown as Record<string, Record<string, unknown>>
  for (const [group, value] of Object.entries(groups)) {
    if (!value || typeof value !== 'object') continue
    for (const [method, fn] of Object.entries(value)) {
      if (typeof fn === 'function') out.add(`${group}.${method}`)
    }
  }
  return out
}

function diff(label: string, expected: Set<string>, actual: Set<string>): string {
  const missing = [...expected].filter((item) => !actual.has(item)).sort()
  const extra = [...actual].filter((item) => !expected.has(item)).sort()
  return `${label}: missing [${missing.join(', ')}] extra [${extra.join(', ')}]`
}

const SHELL: ShellInfo = {
  shell: 'tauri',
  version: '0.19.0',
  tauri: '2',
  webview: 'WebKitGTK',
  runtime: 'none',
  ping: 'pong'
}

function transport(invoke: BridgeTransport['invoke'], listen?: BridgeTransport['listen']): BridgeTransport {
  return {
    invoke,
    listen:
      listen ??
      (async () => {
        return () => {}
      })
  }
}

const declared = interfaceMethods(readFileSync(join(root, 'src/shared/llamaApi.ts'), 'utf8'))
const mock = createLlamaMock()
const tauri = createTauriLlama({
  transport: transport(async () => ({ ok: true, value: null }))
})
assert.ok(declared.size > 100, `interface only declared ${declared.size} methods`)
ok(`LlamaGuiApi declares ${declared.size} methods`)

for (const [label, api] of [
  ['mock', mock],
  ['tauri adapter', tauri]
] as const) {
  const got = methodsOf(api)
  assert.deepEqual(got, declared, diff(label, declared, got))
  ok(`${label} has every LlamaGuiApi method and nothing else`)
}

const fixture = llamaCalls(`
  // window.llama.fake.nope()
  /* window.llama.also.nope() */
  const hidden = "window.llama.string.nope()"
  void window.llama.gpu
    .sensors()
  window.llama?.network.get()
`)
assert.deepEqual([...fixture].sort(), ['gpu.sensors', 'network.get'])
ok('call scanner skips comments and strings and joins a line break')

const called = new Set<string>()
for (const file of walk(join(root, 'src/renderer'))) {
  for (const call of llamaCalls(readFileSync(file, 'utf8'))) called.add(call)
}
assert.ok(called.size > 40, `only found ${called.size} window.llama calls`)
for (const call of called) {
  assert.ok(declared.has(call), `${call} is called in src/renderer but missing from LlamaGuiApi`)
  assert.equal(methodsOf(mock).has(call), true)
  assert.equal(methodsOf(tauri).has(call), true)
}
for (const needle of ['data.setRetention', 'gpu.sensors', 'official.setUpdate', 'coding.git', 'network.setOffline']) {
  assert.ok(called.has(needle), `scanner missed ${needle}`)
}
ok(`${called.size} window.llama calls in src/renderer are on the interface, Tauri adapter, and mock`)

assert.equal(bridgeCommand('server', 'startRouter'), 'server_start_router')
assert.equal(bridgeCommand('localApi', 'lanAddresses'), 'local_api_lan_addresses')
assert.equal(bridgeCommand('contextMenu', 'send'), 'context_menu_send')
assert.equal(bridgeEvent('server', 'onStatus'), 'server:status')
assert.equal(bridgeEvent('models', 'onMeasureSpeculationProgress'), 'models:measure-speculation-progress')
assert.equal(bridgeEvent('contextMenu', 'onShow'), 'context-menu:show')
assert.equal(bridgeEvent('coding', 'onRunsChanged'), 'coding:runs-changed')
ok('command and event names follow one rule')

assert.equal(unwrapBridge({ ok: true, value: 7 }), 7)
assert.throws(() => unwrapBridge({ ok: false, error: 'nope' }), /nope/)
ok('the ok envelope unwraps, and an error in it is thrown')

const seen: { command: string; args: Record<string, unknown> }[] = []
const heard: string[] = []
const closed: string[] = []
const expectedCommands = new Set<string>([SHELL_INFO_COMMAND])
const expectedEvents = new Set<string>()
for (const path of declared) {
  const [group, method] = path.split('.') as [string, string]
  if (/^on[A-Z]/.test(method)) expectedEvents.add(bridgeEvent(group, method))
  else {
    expectedCommands.add(bridgeCommand(group, method))
  }
}
const about = await createLlamaMock().app.about()
const wired = createTauriLlama({
  transport: transport(
    async (command, args) => {
      seen.push({ command, args })
      if (command === SHELL_INFO_COMMAND) return { ok: true, value: SHELL }
      if (command === 'app_about') return { ok: true, value: about }
      return { ok: true, value: null }
    },
    async (event) => {
      heard.push(event)
      return () => {
        closed.push(event)
      }
    }
  )
})

const pending: Promise<unknown>[] = []
const offs: Array<() => void> = []
const groups = wired as unknown as Record<string, Record<string, (...args: never[]) => unknown>>
for (const path of declared) {
  const [group, method] = path.split('.') as [string, string]
  const fn = groups[group]?.[method]
  assert.equal(typeof fn, 'function', path)
  if (/^on[A-Z]/.test(method)) offs.push(fn?.((() => {}) as never) as () => void)
  else {
    const result = fn?.()
    if (result && typeof (result as Promise<unknown>).then === 'function') pending.push(result as Promise<unknown>)
  }
}
await Promise.all(pending)
await Promise.resolve()
await Promise.resolve()
for (const off of offs) off()

const invoked = new Set(seen.map((call) => call.command))
assert.deepEqual(invoked, expectedCommands, diff('commands', expectedCommands, invoked))
assert.deepEqual(new Set(heard), expectedEvents, diff('events', expectedEvents, new Set(heard)))
assert.deepEqual(new Set(closed), expectedEvents, diff('unsubscribe', expectedEvents, new Set(closed)))
const start = seen.find((call) => call.command === 'server_start')
assert.deepEqual(start?.args, { config: undefined })
ok('every method invokes its command name and every subscription listens to its event')

// The other half of the contract is what Rust registers and what each command takes.
const rust = ['commands.rs', 'commands_phase5.rs', 'bridge.rs']
  .map((file) => readFileSync(join(root, 'src-tauri/src', file), 'utf8'))
  .join('\n')
const handler = /generate_handler!\[([\s\S]*?)\]/.exec(readFileSync(join(root, 'src-tauri/src/lib.rs'), 'utf8'))?.[1] ?? ''
const registered = new Set([...handler.matchAll(/(\w+)\s*,/g)].map((m) => m[1] ?? ''))
for (const { command, args } of seen) {
  assert.ok(registered.has(command), `${command} is not registered in lib.rs`)
  const params = new RegExp(`fn ${command}\\(([\\s\\S]*?)\\) ->`).exec(rust)?.[1]
  assert.notEqual(params, undefined, `${command} has no Rust function`)
  const takes = [...(params ?? '').matchAll(/(\w+):\s*([^,]*(?:<[^>]*>)?)/g)]
    .filter(([, , type]) => !/^(State|AppHandle|WebviewWindow)\b/.test(type ?? ''))
    .map(([, name, type]) => ({
      name: (name ?? '').replace(/_(\w)/g, (_, c: string) => c.toUpperCase()),
      optional: (type ?? '').startsWith('Option')
    }))
  for (const key of Object.keys(args)) assert.ok(takes.some((t) => t.name === key), `${command} is sent ${key}, which it does not take`)
  for (const t of takes) assert.ok(t.optional || t.name in args, `${command} needs ${t.name}, which is not sent`)
}
ok('every command is registered in Rust, and is sent the arguments it takes')

let stray = 0
const quiet = createTauriLlama({
  transport: transport(async (command) => {
    stray++
    if (command === 'app_about') return { ok: true, value: await createLlamaMock().app.about() }
    if (command === 'server_status') return { ok: true, value: await createLlamaMock().server.status() }
    if (command === 'chat_list') return { ok: true, value: [] }
    assert.equal(command, SHELL_INFO_COMMAND)
    return { ok: true, value: SHELL }
  })
})
assert.equal((await quiet.server.status()).phase, 'stopped')
assert.equal((await quiet.chat.list()).length, 0)
assert.equal(stray, 2)
const probed = await quiet.app.about()
assert.equal(probed.version, SHELL.version)
assert.equal(probed.electron, 'Tauri 2')
assert.equal(probed.chrome, 'WebKitGTK')
assert.equal(probed.name, 'Lowerbeam')
assert.equal(stray, 4)
ok('live Phase 3, Phase 4, and Phase 5 commands invoke, and about() performs the live shell_info invoke')

// Tauri's own rejections, and a refusal from Rust that happens to read like one.
for (const said of ['command downloads_start not found', 'That path is not allowed', 'server_status not allowed on window main']) {
  const refusing = createTauriLlama({
    transport: transport(async () => {
      throw said
    })
  })
  const is = (err: unknown): boolean => err instanceof Error && err.message === said
  await assert.rejects(refusing.downloads.start('r', 'f', 1), is)
  await assert.rejects(refusing.server.status(), is)
  await assert.rejects(refusing.app.about(), is)
}
ok('a native rejection reaches the page as an Error with its words, never as a mock answer')

const failing = createTauriLlama({
  transport: transport(async (command) => {
    if (command === 'server_status') return { ok: false, error: 'down' }
    return { ok: true, value: SHELL }
  })
})
await assert.rejects(failing.server.status(), /down/)
ok('an ok:false envelope rejects with the error string')

const stopped = await createLlamaMock().server.status()
const ready = createTauriLlama({
  transport: transport(async (command, args) => {
    assert.equal(command, 'server_status')
    assert.deepEqual(args, {})
    return { ok: true, value: { ...stopped, phase: 'ready' as const } }
  })
})
assert.equal((await ready.server.status()).phase, 'ready')
ok('a live command returns the envelope value instead of the mock')

assert.equal((await chooseLlamaBridge({ inTauri: false }).app.about()).version.includes('phase0'), true)
const chosen = chooseLlamaBridge({
  inTauri: true,
  transport: transport(async (command) => {
    if (command === 'app_about') return { ok: true, value: await createLlamaMock().app.about() }
    assert.equal(command, SHELL_INFO_COMMAND)
    return { ok: true, value: SHELL }
  })
})
assert.equal((await chosen.app.about()).electron, 'Tauri 2')
ok('the bootstrap picks Tauri inside the shell, and the mock anywhere else')

console.log(`${n} assertions passed`)
