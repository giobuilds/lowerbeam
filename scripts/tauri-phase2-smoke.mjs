#!/usr/bin/env node
/**
 * Phase 2 runtime smoke test.
 *
 * Starts the release binary under Xvfb against a fresh data folder and checks
 * that the window paints, the data folder is private, and an offline toggle
 * survives a restart.
 */
import { spawn } from 'node:child_process'
import { mkdtemp, mkdir, readFile, rm, stat, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'

const binary = process.argv[2] ?? 'src-tauri/target/release/lowerbeam'
const inspectorPort = 9230

function mode(path) {
  return stat(path).then((info) => info.mode & 0o777)
}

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
      throw new Error(result.exceptionDetails.text ?? 'evaluate failed')
    }
    return result.result?.value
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
    delay(4000).then(() => false)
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

const root = await mkdtemp(join(tmpdir(), 'lb-phase2-'))
const dataDir = join(root, 'Lowerbeam')
const home = join(root, 'home')
const runtime = join(root, 'runtime')
await mkdir(home, { recursive: true })
await mkdir(runtime, { recursive: true, mode: 0o700 })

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
  GDK_BACKEND: 'x11'
}

const helpers = []
helpers.push(
  spawn('/usr/libexec/at-spi-bus-launcher', ['--launch-immediately'], {
    env,
    stdio: 'ignore'
  })
)
await delay(300)

let first
let second
let inspector
try {
  const started = Date.now()
  first = launch(env)
  inspector = await openInspector()
  await waitFor('Chat paint', async () => {
    const text = await bodyText(inspector)
    return typeof text === 'string' && text.includes('Ask something below') && text.includes('Chat')
  })
  const coldStartMs = Date.now() - started

  const tabs = [
    ['Chat', 'Ask something below'],
    ['Coding', 'Choose a folder'],
    ['Server', 'official llama.cpp build'],
    ['Models', 'Chat-runnable only'],
    ['Tuning', 'Measures how launch settings affect speed']
  ]
  for (const [tab, needle] of tabs) {
    await inspector.evaluate(`
      (() => {
        const button = [...document.querySelectorAll('button')].find((el) => el.textContent.trim().startsWith(${JSON.stringify(tab)}));
        if (!button) throw new Error('missing tab');
        button.click();
        return true;
      })()
    `)
    await waitFor(`${tab} paint`, async () => {
      const text = await bodyText(inspector)
      return typeof text === 'string' && text.includes(needle)
    })
  }

  const dirMode = await mode(dataDir)
  if (dirMode !== 0o700) throw new Error(`data directory mode is ${dirMode.toString(8)}, expected 700`)

  await inspector.evaluate(`window.llama.network.setOffline(true).then(() => {
    const badge = [...document.querySelectorAll('button')].find((el) => el.getAttribute('aria-pressed') !== null);
    return badge ? badge.textContent : '';
  })`)
  await waitFor('Offline badge', async () => {
    const text = await bodyText(inspector)
    return typeof text === 'string' && text.includes('Offline')
  })
  const settingsPath = join(dataDir, 'settings.json')
  await waitFor('settings write', async () => {
    try {
      const saved = JSON.parse(await readFile(settingsPath, 'utf8'))
      return saved.offline === true
    } catch {
      return false
    }
  })
  const settingsMode = await mode(settingsPath)
  if (settingsMode !== 0o600) throw new Error(`settings.json mode is ${settingsMode.toString(8)}, expected 600`)

  await delay(200)
  if (first.stderr().trim()) throw new Error(`stderr was not empty:\n${first.stderr()}`)

  inspector.close()
  await stop(first)
  await waitFor('inspector port free', async () => {
    try {
      await fetch(`http://127.0.0.1:${inspectorPort}/`)
      return false
    } catch {
      return true
    }
  })

  second = launch(env)
  inspector = await openInspector()
  await waitFor('offline reload', async () => {
    const saved = JSON.parse(await readFile(settingsPath, 'utf8'))
    const text = await bodyText(inspector)
    return saved.offline === true && typeof text === 'string' && text.includes('Offline')
  })
  await delay(200)
  if (second.stderr().trim()) throw new Error(`restart stderr was not empty:\n${second.stderr()}`)

  const report = {
    coldStartMs,
    dataDirMode: dirMode.toString(8),
    settingsMode: settingsMode.toString(8),
    offlineReloaded: true
  }
  await writeFile(join(tmpdir(), 'lb-phase2-smoke.json'), JSON.stringify(report, null, 2))
  console.log(JSON.stringify(report))
} catch (err) {
  if (first) console.error('first stderr:\n' + first.stderr())
  if (second) console.error('second stderr:\n' + second.stderr())
  throw err
} finally {
  inspector?.close()
  await stop(first)
  await stop(second)
  for (const helper of helpers) helper.kill('SIGTERM')
  dbus.kill('SIGTERM')
  await delay(200)
  await rm(root, { recursive: true, force: true })
}
