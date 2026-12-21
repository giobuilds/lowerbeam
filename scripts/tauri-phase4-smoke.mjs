#!/usr/bin/env node
/**
 * Phase 4 runtime smoke test.
 *
 * Starts the release binary under Xvfb, paints Chat, streams a reply from a
 * mock llama-server through the Rust backend, persists the chat, and reloads
 * it after a restart. stderr must stay empty.
 */
import { spawn } from 'node:child_process'
import { readdirSync, readFileSync } from 'node:fs'
import { chmod, copyFile, mkdtemp, mkdir, readdir, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { setTimeout as delay } from 'node:timers/promises'

const binary = process.argv[2] ?? 'src-tauri/target/release/lowerbeam'
const inspectorPort = 9232
const here = dirname(fileURLToPath(import.meta.url))

async function waitFor(label, fn, timeoutMs = 20000) {
  const start = Date.now()
  let last
  while (Date.now() - start < timeoutMs) {
    try {
      const value = await fn()
      if (value) return value
    } catch (err) {
      last = err
    }
    await delay(100)
  }
  throw new Error(`${label} timed out${last ? `: ${last.message ?? last}` : ''}`)
}

async function discoverTarget() {
  const html = await fetch(`http://127.0.0.1:${inspectorPort}/`).then((res) => res.text())
  const match = html.match(/\/socket\/\d+\/\d+\/WebPage/)
  return match ? `ws://127.0.0.1:${inspectorPort}${match[0]}` : null
}

class Inspector {
  constructor(url) {
    this.url = url
    this.nextId = 1
    this.pending = new Map()
    this.page = null
  }

  async connect() {
    this.ws = new WebSocket(this.url)
    this.ws.addEventListener('message', (event) => {
      const message = JSON.parse(String(event.data))
      if (message.method === 'Target.targetCreated' && message.params?.targetInfo?.type === 'page') {
        this.page = message.params.targetInfo.targetId
      }
      if (message.method === 'Target.dispatchMessageFromTarget') {
        const inner = JSON.parse(message.params.message)
        if (inner.id && this.pending.has(inner.id)) {
          const { resolve, reject } = this.pending.get(inner.id)
          this.pending.delete(inner.id)
          if (inner.error) reject(new Error(JSON.stringify(inner.error)))
          else resolve(inner.result)
        }
      }
    })
    await new Promise((resolve, reject) => {
      this.ws.addEventListener('open', resolve)
      this.ws.addEventListener('error', reject)
    })
    await waitFor('inspector page', async () => this.page)
  }

  send(method, params = {}) {
    const id = this.nextId++
    const inner = JSON.stringify({ id, method, params })
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject })
      this.ws.send(
        JSON.stringify({
          id: 100000 + id,
          method: 'Target.sendMessageToTarget',
          params: { targetId: this.page, message: inner }
        })
      )
    })
  }

  async evaluate(expression) {
    const result = await this.send('Runtime.evaluate', {
      expression,
      awaitPromise: true,
      returnByValue: true
    })
    if (result.exceptionDetails) {
      throw new Error(result.exceptionDetails.text ?? JSON.stringify(result.exceptionDetails))
    }
    return result.result?.value
  }

  async evaluateAsync(setup) {
    await this.evaluate(`
      (() => {
        window.__lbSmoke = { pending: true };
        Promise.resolve()
          .then(() => { ${setup} })
          .then((value) => { window.__lbSmoke = { pending: false, value }; })
          .catch((err) => { window.__lbSmoke = { pending: false, error: String(err && err.message ? err.message : err) }; });
        return true;
      })()
    `)
    return waitFor('async evaluate', async () => {
      const state = await this.evaluate('window.__lbSmoke')
      if (!state || state.pending) return null
      if (state.error) throw new Error(state.error)
      return state.value ?? true
    })
  }

  close() {
    this.ws?.close()
  }
}

function launch(env) {
  const child = spawn(binary, [], { env, stdio: ['ignore', 'pipe', 'pipe'] })
  let stderr = ''
  child.stderr.on('data', (chunk) => {
    stderr += chunk.toString()
  })
  child.stdout.on('data', () => {})
  return { child, stderr: () => stderr }
}

async function stop(app) {
  if (!app || app.child.exitCode !== null) return
  app.child.kill('SIGTERM')
  const exited = await Promise.race([
    new Promise((resolve) => app.child.once('exit', () => resolve(true))),
    delay(8000).then(() => false)
  ])
  if (!exited) app.child.kill('SIGKILL')
}

async function openInspector() {
  const url = await waitFor('inspector target', discoverTarget, 25000)
  const inspector = new Inspector(url)
  await inspector.connect()
  return inspector
}

async function bodyText(inspector) {
  return inspector.evaluate('document.body ? document.body.innerText : ""')
}

function rssTree(rootPid) {
  const byParent = new Map()
  for (const name of readdirSync('/proc')) {
    if (!/^\d+$/.test(name)) continue
    const pid = Number(name)
    try {
      const stat = readFileSync(`/proc/${pid}/status`, 'utf8')
      const ppid = Number(/PPid:\s+(\d+)/.exec(stat)?.[1] ?? 0)
      const procName = /Name:\s+(\S+)/.exec(stat)?.[1] ?? String(pid)
      const rssKiB = Number(/VmRSS:\s+(\d+)/.exec(stat)?.[1] ?? 0)
      if (!byParent.has(ppid)) byParent.set(ppid, [])
      byParent.get(ppid).push({ pid, name: procName, rssKiB })
    } catch {
      // process exited
    }
  }
  const rows = []
  const walk = (pid) => {
    try {
      const stat = readFileSync(`/proc/${pid}/status`, 'utf8')
      rows.push({
        pid,
        name: /Name:\s+(\S+)/.exec(stat)?.[1] ?? String(pid),
        rssKiB: Number(/VmRSS:\s+(\d+)/.exec(stat)?.[1] ?? 0)
      })
    } catch {
      return
    }
    for (const child of byParent.get(pid) ?? []) walk(child.pid)
  }
  walk(rootPid)
  return rows
}

async function savedChats(dataDir) {
  const dir = join(dataDir, 'conversations')
  try {
    const names = (await readdir(dir)).filter((name) => name.endsWith('.json'))
    const chats = []
    for (const name of names) {
      chats.push(JSON.parse(await readFile(join(dir, name), 'utf8')))
    }
    return chats
  } catch {
    return []
  }
}

const root = await mkdtemp(join(tmpdir(), 'lb-phase4-'))
const dataDir = join(root, 'Lowerbeam')
const home = join(root, 'home')
const runtime = join(root, 'runtime')
await mkdir(home, { recursive: true })
await mkdir(runtime, { recursive: true, mode: 0o700 })
await mkdir(dataDir, { recursive: true, mode: 0o700 })

const fake = join(root, 'llama')
await copyFile(join(here, '../src-tauri/tests/fixtures/fake-llama.sh'), fake)
await chmod(fake, 0o755)
await writeFile(
  join(dataDir, 'settings.json'),
  JSON.stringify({ binaryPath: fake, theme: 'system', offline: false }, null, 2),
  { mode: 0o600 }
)

const dbus = spawn('dbus-daemon', ['--session', '--nofork', '--print-address=1'], {
  env: { ...process.env, HOME: home, XDG_RUNTIME_DIR: runtime },
  stdio: ['ignore', 'pipe', 'pipe']
})
const dbusAddress = await new Promise((resolve, reject) => {
  let out = ''
  dbus.stdout.on('data', (chunk) => {
    out += chunk.toString()
    if (out.includes('\n')) resolve(out.trim())
  })
  dbus.once('exit', (code) => reject(new Error(`dbus-daemon exited ${code}`)))
})

const env = {
  ...process.env,
  HOME: home,
  LOWERBEAM_DATA_DIR: dataDir,
  XDG_CONFIG_HOME: join(root, 'xdg-config'),
  XDG_DATA_HOME: join(root, 'xdg-data'),
  XDG_CACHE_HOME: join(root, 'xdg-cache'),
  XDG_RUNTIME_DIR: runtime,
  DBUS_SESSION_BUS_ADDRESS: dbusAddress,
  WEBKIT_INSPECTOR_HTTP_SERVER: `127.0.0.1:${inspectorPort}`,
  WEBKIT_DISABLE_DMABUF_RENDERER: '1',
  WEBKIT_DISABLE_COMPOSITING_MODE: '1',
  LIBGL_ALWAYS_SOFTWARE: '1',
  GDK_BACKEND: 'x11',
  FAKE_LOAD_MS: '200'
}

const helpers = []
helpers.push(
  spawn('/usr/libexec/at-spi-bus-launcher', ['--launch-immediately'], {
    env,
    stdio: 'ignore'
  })
)
await delay(300)

let app
let inspector
try {
  const started = Date.now()
  app = launch(env)
  inspector = await openInspector()
  await waitFor('Chat paint', async () => {
    const text = await bodyText(inspector)
    return typeof text === 'string' && text.includes('Ask something below') && text.includes('Chat')
  })
  const coldStartMs = Date.now() - started
  await delay(5000)
  const rss = rssTree(app.child.pid)
  const rssKiB = rss.reduce((sum, row) => sum + row.rssKiB, 0)

  const startedStatus = await inspector.evaluateAsync(`
    return window.llama.server.start({
      modelPath: '/fake/model.gguf',
      autoFit: false,
      gpuLayers: 0,
      contextSize: 256,
      flashAttn: false,
      noWarmup: true,
      cacheTypeK: 'f16',
      cacheTypeV: 'f16',
      parallel: 1,
      threads: -1,
      cpuMoeLayers: 0,
      mmprojPath: null,
      extraArgs: '',
      embed: false
    })
  `)
  if (!startedStatus?.pid) throw new Error(`start did not return a pid: ${JSON.stringify(startedStatus)}`)

  await waitFor('server ready', async () => {
    const status = await inspector.evaluateAsync('return window.llama.server.status()')
    if (status?.phase === 'crashed') throw new Error(status.error ?? 'crashed')
    return status?.phase === 'ready' ? status : null
  }, 20000)

  await inspector.evaluate(`
    (() => {
      const area = document.querySelector('textarea');
      if (!area) throw new Error('missing composer');
      const setter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set;
      setter.call(area, 'Say hello from the smoke test');
      area.dispatchEvent(new Event('input', { bubbles: true }));
      return true;
    })()
  `)
  await inspector.evaluate(`
    (() => {
      const button = [...document.querySelectorAll('button')].find((el) => el.textContent.trim() === 'Send');
      if (!button) throw new Error('missing Send');
      button.click();
      return true;
    })()
  `)

  await waitFor('streamed reply', async () => {
    const text = await bodyText(inspector)
    return typeof text === 'string' && text.includes('Hello from mock')
  }, 20000)

  const persisted = await waitFor('chat persisted', async () => {
    const chats = await savedChats(dataDir)
    return chats.find((chat) =>
      Array.isArray(chat.messages) && chat.messages.some((message) => String(message.content ?? '').includes('Hello from mock'))
    )
  }, 15000)

  inspector.close()
  await stop(app)
  await delay(400)

  app = launch(env)
  inspector = await openInspector()
  await waitFor('Chat paint after restart', async () => {
    const text = await bodyText(inspector)
    return typeof text === 'string' && text.includes('Chat')
  })
  await waitFor('chat reloaded', async () => {
    const listed = await inspector.evaluateAsync('return window.llama.chat.list()')
    if (!Array.isArray(listed) || listed.length === 0) return null
    const opened = await inspector.evaluateAsync(`return window.llama.chat.get(${JSON.stringify(persisted.id)})`)
    return opened?.messages?.some((message) => String(message.content ?? '').includes('Hello from mock')) ? opened : null
  }, 20000)

  await delay(200)
  const stderrBytes = Buffer.byteLength(app.stderr())
  if (stderrBytes !== 0) throw new Error(`stderr was not empty (${stderrBytes} bytes):\n${app.stderr()}`)

  const report = {
    coldStartMs,
    conversationId: persisted.id,
    stderrBytes,
    idleRssKiB: rssKiB,
    idleRssMiB: Number((rssKiB / 1024).toFixed(1)),
    rss
  }
  await writeFile(join(tmpdir(), 'lb-phase4-smoke.json'), JSON.stringify(report, null, 2))
  console.log(JSON.stringify(report))
} catch (err) {
  if (app) console.error('stderr:\n' + app.stderr())
  throw err
} finally {
  inspector?.close()
  await stop(app)
  for (const helper of helpers) helper.kill('SIGTERM')
  dbus.kill('SIGTERM')
  await delay(200)
  await rm(root, { recursive: true, force: true })
}
