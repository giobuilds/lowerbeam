#!/usr/bin/env node
/**
 * Runs the built app and checks that it works: `npm run test:app`.
 *
 * The unit suites check the window and the Rust side apart. This starts the
 * real binary, clicks in the real window and calls commands through
 * `window.llama`, so a command that hangs, an argument the two sides name
 * differently or a tab that does not paint fails here.
 *
 *   node scripts/smoke.mjs [--artifacts dir] [path to the binary]
 *
 * Needs Linux with Xvfb, dbus-daemon, bubblewrap, git and python3. With mutter
 * it also starts the app on a Wayland desktop. It opens no window on your
 * desktop, uses a temporary data folder, and talks only to the stand-ins it
 * starts on this machine: a fake llama.cpp, an MCP server and a web server.
 * On a failure, `--artifacts` keeps a screenshot and the app's stderr.
 */
import { execFileSync, spawn, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { existsSync, readFileSync, readlinkSync, realpathSync } from 'node:fs'
import { chmod, copyFile, mkdir, mkdtemp, readdir, rm, stat, symlink, writeFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import { createServer as createSocket } from 'node:net'
import { tmpdir } from 'node:os'
import { basename, dirname, join, resolve } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'

const repo = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const fixtures = join(repo, 'src-tauri/tests/fixtures')
const args = process.argv.slice(2)
const flag = args.indexOf('--artifacts')
const artifacts = flag >= 0 ? resolve(args.splice(flag, 2)[1] ?? 'smoke-artifacts') : null
const binary = resolve(args[0] ?? join(repo, 'src-tauri/target/release/lowerbeam'))

// Files made here stand for the app's own, which only their owner can read.
process.umask(0o077)

/** Stderr that says something about a headless session, not about the app. */
const EXPECTED_STDERR = [/^\s*$/, /a11y bus/, /atspi registered event listeners/]

/** A bus that starts no services, so no desktop portal or keyring joins in. */
const BUS = (folder) => `<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
  "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir=${folder}</listen>
  <policy context="default"><allow user="*"/><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy>
</busconfig>`

/** Ask every Lowerbeam window on the display to close, as its title bar's button does. */
const CLOSE_WINDOW = `
import ctypes as c
x = c.CDLL('libX11.so.6')
x.XOpenDisplay.restype = c.c_void_p
x.XDefaultRootWindow.restype = x.XInternAtom.restype = c.c_ulong
class Message(c.Structure):
    _fields_ = [('type', c.c_int), ('serial', c.c_ulong), ('sent', c.c_int), ('display', c.c_void_p),
                ('window', c.c_ulong), ('kind', c.c_ulong), ('format', c.c_int), ('data', c.c_long * 5)]
class Event(c.Union):
    _fields_ = [('message', Message), ('pad', c.c_long * 24)]
d = c.c_void_p(x.XOpenDisplay(None))
atom = lambda name: x.XInternAtom(d, name, 0)
a, b, n, windows = c.c_ulong(), c.c_ulong(), c.c_uint(), c.POINTER(c.c_ulong)()
x.XQueryTree(d, c.c_ulong(x.XDefaultRootWindow(d)), c.byref(a), c.byref(b), c.byref(windows), c.byref(n))
for window in windows[:n.value]:
    name = c.c_char_p()
    x.XFetchName(d, c.c_ulong(window), c.byref(name))
    if (name.value or b'').startswith(b'Lowerbeam'):
        event = Event()
        event.message = Message(33, 0, 1, d, window, atom(b'WM_PROTOCOLS'), 32, (c.c_long * 5)(atom(b'WM_DELETE_WINDOW')))
        x.XSendEvent(d, c.c_ulong(window), 0, c.c_long(0), c.byref(event))
x.XSync(d, 0)
`

const LAUNCH = {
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
}

// ---------------------------------------------------------------- helpers

function must(ok, why) {
  if (!ok) throw new Error(typeof why === 'string' ? why : JSON.stringify(why))
}

async function waitFor(what, fn, timeoutMs = 20000) {
  const start = Date.now()
  let last
  while (Date.now() - start < timeoutMs) {
    try {
      const value = await fn()
      if (value) return value
    } catch (err) {
      if (err.fatal) throw err
      last = err
    }
    await delay(50)
  }
  throw new Error(`${what}: nothing after ${timeoutMs / 1000} s${last ? ` (${last.message})` : ''}`)
}

const cleanups = []
/** Start a helper program that ends with this script. */
function helper(command, argv, options) {
  const child = spawn(command, argv, options)
  child.once('error', (err) => {
    console.error(`could not start ${command}: ${err.message}`)
    process.exit(1)
  })
  cleanups.push(() => child.kill('SIGTERM'))
  return child
}

function firstLine(child, stream, what) {
  return new Promise((done, fail) => {
    let out = ''
    stream.on('data', (chunk) => {
      out += chunk
      if (out.includes('\n')) done(out.split('\n')[0].trim())
    })
    child.once('exit', (code) => fail(new Error(`${what} exited with ${code}`)))
  })
}

function freePort() {
  return new Promise((done) => {
    const socket = createSocket().listen(0, '127.0.0.1', () => {
      const { port } = socket.address()
      socket.close(() => done(port))
    })
  })
}

/** Xvfb on a display number it picks itself. */
async function startDisplay() {
  const xvfb = helper('Xvfb', ['-displayfd', '3', '-screen', '0', '1280x900x24', '-nolisten', 'tcp'], {
    stdio: ['ignore', 'ignore', 'ignore', 'pipe']
  })
  return `:${await firstLine(xvfb, xvfb.stdio[3], 'Xvfb')}`
}

/** Stands in for the update feed, a SearXNG instance and an HTTP MCP server. */
async function startWeb() {
  const web = { served: 0 }
  const answer = (request) => {
    if (request.method === 'tools/list') return { tools: [{ name: 'say', inputSchema: { type: 'object' } }] }
    if (request.method === 'tools/call') return { content: [{ type: 'text', text: 'hello over http' }] }
    return { protocolVersion: '2025-06-18', capabilities: { tools: {} }, serverInfo: { name: 'web', version: '0' } }
  }
  const server = createServer(async (req, res) => {
    let raw = ''
    for await (const chunk of req) raw += chunk
    let body = {}
    if (req.url.startsWith('/feed')) body = { tag_name: 'v999.0.0' }
    if (req.url.includes('/search')) body = { results: [{ url: 'https://example.com/a', title: 'A', content: 'found it' }] }
    if (req.url.startsWith('/mcp')) {
      const request = JSON.parse(raw || '{}')
      // An older server: it wants a greeting, then its session named each time.
      const greeted = req.headers['mcp-session-id'] === 'smoke' && req.headers['mcp-protocol-version'] === '2025-06-18'
      if (request.method === 'initialize') res.setHeader('mcp-session-id', 'smoke')
      else if (!greeted) return res.writeHead(400).end('No valid session')
      if (request.id === undefined) return res.writeHead(202).end()
      body = { jsonrpc: '2.0', id: request.id, result: answer(request) }
      if (request.method === 'tools/call') {
        await delay(1000)
        res.setHeader('content-type', 'text/event-stream')
        return res.end(`event: message\ndata: ${JSON.stringify(body)}\n\n`)
      }
    }
    if (req.url.startsWith('/slow')) await delay(1000)
    web.served++
    res.setHeader('content-type', 'application/json')
    res.end(JSON.stringify(body))
  })
  await new Promise((done) => server.listen(0, '127.0.0.1', done))
  cleanups.push(() => {
    server.closeAllConnections()
    server.close()
  })
  web.url = `http://127.0.0.1:${server.address().port}`
  return web
}

// ---------------------------------------------------------------- the window

/** The page, through WebKit's remote inspector. */
class Page {
  static async open(port, app) {
    const path = await waitFor('the window', async () => {
      if (app.exitCode !== null || app.signalCode !== null) {
        throw Object.assign(new Error(`the app ended with ${app.signalCode ?? app.exitCode}`), { fatal: true })
      }
      const html = await fetch(`http://127.0.0.1:${port}/`).then((res) => res.text())
      return html.match(/\/socket\/\d+\/\d+\/WebPage/)?.[0]
    }, 30000)
    const page = new Page()
    page.nextId = 1
    page.pending = new Map()
    page.socket = new WebSocket(`ws://127.0.0.1:${port}${path}`)
    page.socket.addEventListener('message', (event) => page.receive(JSON.parse(String(event.data))))
    page.socket.addEventListener('close', () => page.fail('the inspector closed'))
    await waitFor('the inspector', async () => page.target)
    return page
  }

  receive({ method, params }) {
    if (method === 'Target.targetCreated' && params.targetInfo.type === 'page') this.target = params.targetInfo.targetId
    if (method !== 'Target.dispatchMessageFromTarget') return
    const message = JSON.parse(params.message)
    const waiting = this.pending.get(message.id)
    if (!waiting) return
    this.pending.delete(message.id)
    if (message.error) waiting.fail(new Error(JSON.stringify(message.error)))
    else waiting.done(message.result)
  }

  fail(why) {
    for (const waiting of this.pending.values()) waiting.fail(new Error(why))
    this.pending.clear()
  }

  send(method, params = {}) {
    const id = this.nextId++
    return new Promise((done, fail) => {
      if (this.socket.readyState !== WebSocket.OPEN) return fail(new Error('the inspector is closed'))
      this.pending.set(id, { done, fail })
      const message = JSON.stringify({ id, method, params })
      const envelope = { id: 1e6 + id, method: 'Target.sendMessageToTarget', params: { targetId: this.target, message } }
      this.socket.send(JSON.stringify(envelope))
    })
  }

  async evaluate(expression) {
    const { result, wasThrown } = await this.send('Runtime.evaluate', { expression, returnByValue: true })
    if (wasThrown) throw new Error(result.description ?? 'the page threw')
    return result.value
  }

  /**
   * Run a function in the page and wait for what it returns. It is sent as
   * text, so it sees only its arguments. The inspector does not wait for a
   * promise, so the page keeps the answer until it is collected.
   */
  async run(fn, ...params) {
    const slot = `smoke${this.nextId}`
    await this.evaluate(`(() => {
      const slot = window.${slot} = {};
      Promise.resolve().then(() => (${fn})(...${JSON.stringify(params)}))
        .then((value) => { slot.value = value }, (err) => { slot.error = String(err?.message ?? err) })
        .finally(() => { slot.done = true });
      return true
    })()`)
    const { value, error } = await waitFor('an answer from the page', async () => {
      const state = await this.evaluate(`window.${slot}`)
      return state.done && state
    })
    await this.evaluate(`delete window.${slot}`)
    if (error !== undefined) throw new Error(error)
    return value
  }

  /** `window.llama.<method>(...params)`. */
  call(method, ...params) {
    return this.run((name, list) => {
      const [group, fn] = name.split('.')
      return window.llama[group][fn](...list)
    }, method, params)
  }

  /** The message a call is refused with. It must arrive as an Error, which is what the page reads. */
  async refusal(method, ...params) {
    const got = await this.run((name, list) => {
      const [group, fn] = name.split('.')
      return window.llama[group][fn](...list).then(
        (answer) => ({ answer: answer ?? null }),
        (err) => ({ isError: err instanceof Error, message: err?.message })
      )
    }, method, params)
    must(got.isError && got.message, `${method} was not refused: ${JSON.stringify(got)}`)
    return got.message
  }

  text() {
    return this.evaluate('document.body?.innerText ?? ""')
  }

  shows(...texts) {
    return waitFor(`the window to show “${texts.join('” and “')}”`, async () => {
      const shown = await this.text()
      return texts.every((text) => shown.includes(text))
    })
  }

  /** Click the button whose text is, or else starts with, or else contains `label`. */
  click(label) {
    return waitFor(`a “${label}” button`, () => this.run((wanted) => {
      const buttons = [...document.querySelectorAll('button')].filter((b) => !b.disabled)
      const text = (b) => b.textContent.trim()
      const button =
        buttons.find((b) => text(b) === wanted) ??
        buttons.find((b) => text(b).startsWith(wanted)) ??
        buttons.find((b) => text(b).includes(wanted))
      button?.click()
      return Boolean(button)
    }, label))
  }

  type(text) {
    return this.run((value) => {
      const area = document.querySelector('textarea')
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(area, value)
      area.dispatchEvent(new Event('input', { bubbles: true }))
    }, text)
  }

  async screenshot() {
    const { dataURL } = await this.send('Page.snapshotRect', { x: 0, y: 0, width: 1280, height: 860, coordinateSystem: 'Viewport' })
    return Buffer.from(dataURL.split(',')[1], 'base64')
  }
}

// ---------------------------------------------------------------- the app

/** One home folder with its own data, which the app can be started in more than once. */
class Session {
  static async create(name, shared, settings) {
    const session = new Session()
    session.name = name
    session.stderr = ''
    session.root = await mkdtemp(join(tmpdir(), 'lowerbeam-smoke-'))
    cleanups.push(() => rm(session.root, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 }))
    const folder = async (path) => {
      await mkdir(join(session.root, path), { recursive: true })
      return join(session.root, path)
    }
    session.data = await folder('Lowerbeam')
    session.project = await folder('project')
    const home = await folder('home')
    // With no desktop portal on the bus, the save window is zenity: this one
    // answers at once, with the name it was offered.
    session.saved = await folder('saved')
    const bin = await folder('bin')
    await writeFile(join(bin, 'zenity'), `#!/bin/sh\nwhile [ $# -gt 0 ]; do case "$1" in --filename) name=$2 ;; --filename=*) name=\${1#*=} ;; esac; shift; done\necho "${session.saved}/$(basename "$name")"\n`)
    await chmod(join(bin, 'zenity'), 0o755)
    // And the browser only writes down what it was asked to open.
    session.opened = join(session.root, 'opened')
    await writeFile(join(bin, 'xdg-open'), `#!/bin/sh\necho "$1" >> "${session.opened}"\n`)
    await chmod(join(bin, 'xdg-open'), 0o755)
    const runtime = await folder('runtime')
    session.llama = join(session.root, 'llama')
    session.mcp = join(session.root, 'mock-mcp.sh')
    await copyFile(join(fixtures, 'fake-llama.sh'), session.llama)
    await copyFile(join(fixtures, 'mock-mcp.sh'), session.mcp)
    await chmod(session.llama, 0o755)
    await chmod(session.mcp, 0o755)
    if (settings) await writeFile(join(session.data, 'settings.json'), JSON.stringify(settings(session)))

    const base = { ...process.env, HOME: home, XDG_RUNTIME_DIR: runtime, PATH: `${bin}:${process.env.PATH}` }
    // A Wayland session would put the window on the desktop.
    delete base.WAYLAND_DISPLAY
    await writeFile(join(session.root, 'bus.conf'), BUS(runtime))
    const dbus = helper('dbus-daemon', [`--config-file=${join(session.root, 'bus.conf')}`, '--nofork', '--print-address=1'], {
      env: base,
      stdio: ['ignore', 'pipe', 'ignore']
    })
    session.bus = dbus.pid
    session.port = await freePort()
    session.env = {
      ...base,
      DISPLAY: shared.display,
      DBUS_SESSION_BUS_ADDRESS: await firstLine(dbus, dbus.stdout, 'dbus-daemon'),
      LOWERBEAM_DATA_DIR: session.data,
      LOWERBEAM_UPDATE_URL: `${shared.web.url}/feed`,
      XDG_CONFIG_HOME: join(home, '.config'),
      XDG_DATA_HOME: join(home, '.local/share'),
      XDG_CACHE_HOME: join(home, '.cache'),
      WEBKIT_INSPECTOR_HTTP_SERVER: `127.0.0.1:${session.port}`,
      WEBKIT_DISABLE_DMABUF_RENDERER: '1',
      WEBKIT_DISABLE_COMPOSITING_MODE: '1',
      LIBGL_ALWAYS_SOFTWARE: '1',
      GDK_BACKEND: 'x11',
      NO_AT_BRIDGE: '1',
      GTK_A11Y: 'none',
      FAKE_LOAD_MS: '200'
    }
    return session
  }

  /**
   * Move to a Wayland desktop with graphics acceleration, as most people have.
   * WebKit takes other paths there. The rest runs on X11, where the window can
   * be closed as a person would.
   */
  async useWayland() {
    const name = 'lowerbeam-smoke'
    const { DISPLAY: _x11, WEBKIT_DISABLE_DMABUF_RENDERER: _a, WEBKIT_DISABLE_COMPOSITING_MODE: _b, LIBGL_ALWAYS_SOFTWARE: _c, ...env } = this.env
    const desktop = helper('mutter', ['--headless', '--wayland', '--no-x11', '--virtual-monitor', '1280x900', '--wayland-display', name], { env, stdio: 'ignore' })
    await waitFor('the Wayland desktop', async () => {
      if (desktop.exitCode !== null) throw Object.assign(new Error(`mutter ended with ${desktop.exitCode}`), { fatal: true })
      return existsSync(join(env.XDG_RUNTIME_DIR, name))
    })
    this.env = { ...env, WAYLAND_DISPLAY: name, GDK_BACKEND: 'wayland' }
    this.wayland = true
  }

  async start() {
    const child = spawn(binary, [], { env: this.env, stdio: ['ignore', 'ignore', 'pipe'] })
    child.stderr.on('data', (chunk) => (this.stderr += chunk))
    cleanups.push(async () => {
      child.kill('SIGKILL')
      for (const { pid } of await this.processes()) {
        try {
          process.kill(pid, 'SIGKILL')
        } catch {
          // It ended by itself.
        }
      }
    })
    this.app = child
    this.page = await Page.open(this.port, child)
    await this.page.shows('Chat')
    return this.page
  }

  /** Close the window, as a person would. A signal would skip what the app does on the way out. */
  async close() {
    const { app } = this
    if (app.exitCode === null && app.signalCode === null) {
      const ended = new Promise((done) => app.once('exit', () => done(true)))
      if (this.wayland) app.kill('SIGTERM')
      else execFileSync('python3', ['-c', CLOSE_WINDOW], { env: this.env, stdio: ['ignore', 'ignore', 'inherit'] })
      if (!(await Promise.race([ended, delay(10000, false)]))) throw new Error('the app did not close within 10 s')
    }
    must(app.exitCode === 0, `the app ended with ${app.signalCode ?? app.exitCode}`)
    this.page?.socket.close()
  }

  /** Follow the app into the process it started in its own place. */
  async restarted() {
    const old = this.app.pid
    this.page.socket.close()
    const mine = (pid) => {
      try {
        return pid !== old && readlinkSync(`/proc/${pid}/exe`) === realpathSync(binary) &&
          readFileSync(`/proc/${pid}/environ`, 'utf8').includes(`LOWERBEAM_DATA_DIR=${this.data}\0`)
      } catch {
        return false
      }
    }
    const pid = await waitFor('the app to start again', async () =>
      (await readdir('/proc')).filter((name) => /^\d+$/.test(name)).map(Number).find(mine), 15000)
    cleanups.push(() => {
      if (mine(pid)) process.kill(pid, 'SIGKILL')
    })
    // Not our child, so there is no exit event or code to be had.
    const watchers = []
    const app = { pid, exitCode: null, signalCode: null, once: (_, done) => watchers.push(done), kill: (signal) => process.kill(pid, signal) }
    const watch = setInterval(() => {
      if (mine(pid)) return
      clearInterval(watch)
      app.exitCode = 0
      for (const done of watchers) done(0)
    }, 50)
    watch.unref()
    this.app = app
    this.page = await Page.open(this.port, app)
    await this.page.shows('Chat')
    return this.page
  }

  /** Programs started from this session's folder: the app's llama-server and MCP servers. */
  async processes() {
    const found = []
    for (const pid of (await readdir('/proc')).filter((name) => /^\d+$/.test(name))) {
      try {
        const command = readFileSync(`/proc/${pid}/cmdline`, 'utf8').replaceAll('\0', ' ')
        if (command.includes(this.root) && Number(pid) !== this.bus) found.push({ pid: Number(pid), command })
      } catch {
        // It ended while we looked.
      }
    }
    return found
  }

  unexpectedStderr() {
    return this.stderr.split('\n').filter((line) => !EXPECTED_STDERR.some((known) => known.test(line)))
  }

  async keepEvidence() {
    if (!artifacts) return
    await mkdir(artifacts, { recursive: true })
    const file = join(artifacts, this.name.replaceAll(' ', '-'))
    await writeFile(`${file}.stderr.txt`, this.stderr)
    if (!this.page) return
    await Promise.race([
      this.page.screenshot().then((png) => writeFile(`${file}.png`, png)),
      delay(5000).then(() => { throw new Error('timed out') })
    ]).catch((err) => console.log(`     no screenshot: ${err.message}`))
  }

  async serverReady() {
    await waitFor('the server to be ready', async () => {
      const status = await this.page.call('server.status')
      if (status.phase === 'crashed') throw Object.assign(new Error(status.error ?? 'the server crashed'), { fatal: true })
      return status.phase === 'ready'
    })
  }
}

// ---------------------------------------------------------------- scenarios

let failures = 0

async function scenario(name, shared, { settings, prepare, body }) {
  console.log(`\n${name}`)
  const session = await Session.create(name, shared, settings)
  const prepared = await prepare?.(session)
  let kept = false
  const check = async (what, fn) => {
    const start = Date.now()
    try {
      await fn()
      console.log(`  ok   ${what} (${Date.now() - start} ms)`)
      return true
    } catch (err) {
      failures++
      console.log(`  FAIL ${what}: ${err.message}`)
      // The first failure is the one worth a picture: later ones may follow from it.
      if (!kept) await session.keepEvidence()
      kept = true
      return false
    }
  }
  if (!(await check('starts', () => session.start()))) {
    console.log(`       ${session.stderr.trim().replaceAll('\n', '\n       ') || 'It wrote nothing to stderr.'}`)
    throw new Error('The app does not start, so nothing else was checked.')
  }
  await body(session, check, prepared)
  await check('closes', () => session.close())
  await check('leaves nothing running', async () => {
    await waitFor('its programs to end', async () => (await session.processes()).length === 0, 5000).catch(async (err) => {
      throw new Error([err.message, ...(await session.processes()).map((p) => p.command)].join('\n       '))
    })
  })
  await check('wrote nothing unexpected to stderr', () => {
    const lines = session.unexpectedStderr()
    must(lines.length === 0, lines.join('\n       '))
  })
}

async function onWayland(session, check) {
  await check('saves a PDF', async () => {
    const path = await session.page.call('chat.savePdf', 'plan.pdf', '<h1>The plan</h1><p>Step one.</p>')
    must(readFileSync(path).subarray(0, 5).toString() === '%PDF-', 'that is not a PDF')
  })
}

/** A bubblewrap that is there and may not start a box, as on Ubuntu 24.04. */
async function refuseTheSandbox(session) {
  const bwrap = join(session.root, 'bin', 'bwrap')
  await writeFile(bwrap, '#!/bin/sh\n[ "$1" = --version ] && echo "bubblewrap 0.9.0" && exit\necho "bwrap: setting up uid map: Permission denied" >&2\nexit 1\n')
  await chmod(bwrap, 0o755)
}

async function firstRun(session, check) {
  const { page } = session
  const tabs = {
    Chat: 'Ask something below',
    Coding: 'Choose a folder',
    Server: 'official llama.cpp build',
    Models: 'Chat-runnable only',
    Tuning: 'Measures how launch settings affect speed'
  }
  for (const [tab, text] of Object.entries(tabs)) {
    await check(`paints the ${tab} tab`, async () => {
      await page.click(tab)
      await page.shows(text)
    })
  }
  const settings = join(session.data, 'settings.json')
  const mode = async (path) => ((await stat(path)).mode & 0o777).toString(8)
  await check('says why Edit and run is off, and links to what to do', async () => {
    await page.click('Coding')
    await waitFor('the reason', () => page.run(() => {
      const why = [...document.querySelectorAll('summary')].find((s) => s.textContent.trim() === 'Edit and run is off. Why?')
      why?.click()
      return Boolean(why)
    }))
    await page.shows('setting up uid map: Permission denied', 'See Requirements in the README')
    await page.run(() => document.querySelector('details[open] a[href$="lowerbeam#requirements"]').click())
    await waitFor('the browser', () => existsSync(session.opened) && readFileSync(session.opened, 'utf8').includes('lowerbeam#requirements'))
    await session.page.screenshot().then((png) => artifacts && mkdir(artifacts, { recursive: true }).then(() => writeFile(join(artifacts, 'edit-and-run-off.png'), png)))
  })
  await check('keeps its data private', async () => {
    await page.call('network.setOffline', true)
    await waitFor('settings.json', () => JSON.parse(readFileSync(settings, 'utf8')).offline === true)
    must((await mode(session.data)) === '700', `the data folder is ${await mode(session.data)}`)
    must((await mode(settings)) === '600', `settings.json is ${await mode(settings)}`)
  })
  await check('refuses the network while offline', async () => {
    const found = await page.call('tools.run', 'web_search', { query: 'q' })
    must(found.ok === false, found)
    must((await page.call('update.check')).phase !== 'checking', 'the update check is still going')
  })
  await check('remembers Offline after a restart', async () => {
    await session.close()
    await (await session.start()).shows('Offline')
  })
}

async function chat(session, check, web) {
  const { page } = session
  let id
  await check('streams a reply and saves it', async () => {
    await page.call('server.start', LAUNCH)
    await session.serverReady()
    await page.type('Say hello from the smoke test')
    await page.click('Send')
    await page.shows('Say hello from the smoke test', 'Hello from mock')
    const folder = join(session.data, 'conversations')
    id = await waitFor('the saved chat', async () => {
      for (const name of (await readdir(folder)).filter((n) => n.endsWith('.json'))) {
        const saved = JSON.parse(readFileSync(join(folder, name), 'utf8'))
        if (saved.messages?.some((m) => String(m.content).includes('Hello from mock'))) return saved.id
      }
    })
  })
  const saved = () => page.call('chat.get', id).then((c) => c.messages)
  /** Send a message and wait for its own reply: the one before it is still the last for a moment. */
  const reply = async (text, button = 'Send') => {
    const before = (await saved()).length
    await page.type(text)
    await page.click(button)
    return waitFor('the reply', async () => {
      const messages = await saved()
      return messages.length === before + 2 && messages.at(-1).content && messages.at(-1)
    })
  }
  await check('fills in the form when a launch profile is shared', async () => {
    // The window takes up the running model when it opens.
    await page.run(() => void setTimeout(() => location.reload(), 0))
    await delay(500)
    await page.click('Server')
    await page.shows('Share')
    await page.click('Share')
    const [url] = await waitFor('the browser', () => existsSync(session.opened) && readFileSync(session.opened, 'utf8').trim().split('\n'))
    const form = new URL(url).searchParams
    must(form.get('template') === 'measurement.yml' && form.get('model') === 'model' && /^tg [\d.]+ t\/s$/.test(form.get('speed')), url)
    must(!url.includes('fake%2F'), `a folder is in it: ${url}`)
    await page.click('Chat')
  })
  await check('fills in the form when an answer is reported', async () => {
    const report = async (include) => {
      const before = readFileSync(session.opened, 'utf8').length
      await page.click('Report')
      await page.shows('Report this answer', 'Include the answer')
      if (include) await page.run(() => [...document.querySelectorAll('label')].find((l) => l.textContent.startsWith('Include the answer')).click())
      await page.click('Continue on GitHub')
      const url = await waitFor('the browser', () => readFileSync(session.opened, 'utf8').slice(before).trim())
      await waitFor('the window to close', () => page.run(() => !document.querySelector('[role="dialog"]')))
      return new URL(url).searchParams
    }
    const without = await report(false)
    must(without.get('template') === 'answer_report.yml' && without.get('version') && !without.has('answer'), String(without))
    const whole = await report(true)
    must(whole.get('answer').includes('Hello from mock'), String(whole))
  })
  await check('sends once when Enter is pressed twice', async () => {
    const before = (await saved()).length
    await page.type('Only once')
    await page.run(() => {
      const enter = () => new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })
      const area = document.querySelector('textarea')
      area.dispatchEvent(enter())
      area.dispatchEvent(enter())
    })
    await waitFor('the reply', async () => (await saved()).at(-1).role === 'assistant' && (await saved()).length > before)
    await delay(500)
    must((await saved()).length === before + 2, await saved())
  })
  await check('does not run a tool that is switched off', async () => {
    web.served = 0
    const { toolCalls: calls } = await reply('[search twice]')
    must(calls?.length === 2 && calls.every((call) => call.ok === false) && web.served === 0, { calls, served: web.served })
  })
  await check('writes a file the chat keeps and can show', async () => {
    const { toolCalls: calls } = await reply('[write a file] please')
    must(calls?.length === 1 && calls[0].name === 'create_file' && calls[0].ok === true, calls)
    await page.shows('plan.md', 'Download')
    await page.click('Preview')
    await page.shows('The plan', 'Step one.')
    must(!existsSync(join(session.data, 'plan.md')) && !existsSync(join(session.data, 'conversations', 'plan.md')), 'it was written to disk')
    await page.click('Download')
    await page.shows(`Saved to ${basename(session.saved)}`)
    must(readFileSync(join(session.saved, 'plan.md'), 'utf8') === '# The plan\n\nStep **one**.\n', 'the file is not what the model wrote')
  })
  await check('keeps the labels and buttons of a reply to one line', async () => {
    const height = await page.run(() => {
      const delete_ = [...document.querySelectorAll('button')].filter((b) => b.textContent.trim() === 'Delete').at(-1)
      const label = [...document.querySelectorAll('span')].filter((s) => s.textContent === 'Model').at(-1)
      return { row: delete_.parentElement.offsetHeight, label: label.offsetHeight }
    })
    must(height.row < 30 && height.label < 30, height)
  })
  await check('saves a PDF, loading nothing from the network', async () => {
    web.served = 0
    const rows = Array.from({ length: 200 }, (_, i) => `<p>Line ${i}</p>`).join('')
    const path = await page.call('chat.savePdf', 'plan.pdf', `<h1>The plan</h1><img src="${web.url}/pixel.png">${rows}`)
    must(path === join(session.saved, 'plan.pdf'), path)
    const pdf = readFileSync(path)
    must(pdf.subarray(0, 5).toString() === '%PDF-' && pdf.length > 5000, `${pdf.length} bytes`)
    must(web.served === 0, 'the page loaded an image')
    must(!(await readdir(session.data)).some((name) => name.endsWith('.tmp')), 'the draft was left behind')
  })
  await check('shows a reply being written as it will look when finished', async () => {
    const shown = () => page.run(() => ({
      html: [...document.querySelectorAll('.markdown')].at(-1)?.innerHTML ?? '',
      writing: [...document.querySelectorAll('button')].some((b) => b.textContent.trim() === 'Stop')
    }))
    await page.type('[a page]')
    await page.click('Send')
    const during = await waitFor('the last words', async () => {
      const now = await shown()
      return now.html.includes('The end.') && now
    })
    must(during.writing, 'the reply had finished already')
    const after = await waitFor('the end of the reply', async () => {
      const now = await shown()
      return !now.writing && now
    })
    // The stand-in ends with spaces, to be caught still writing. They do not show.
    const flat = (html) => html.replace(/\s+/g, ' ').replace(/ ?(<[^>]*>) ?/g, '$1')
    must(flat(during.html) === flat(after.html), { during: during.html, after: after.html })
    must(after.html.includes('hljs-') && !/onerror|<script/.test(during.html + after.html), after.html)
    must(!(await page.evaluate('window.hacked')), 'the reply ran a script')
  })
  await check('stops a reply and keeps what it said', async () => {
    await page.type('[slowly] count')
    await page.click('Send')
    await page.shows('word3')
    await page.click('Stop')
    const last = await waitFor('the stopped reply', async () => {
      const message = (await saved()).at(-1)
      return message.stopped && message
    }, 3000)
    must(last.content.includes('word3') && !last.content.includes('word90'), last)
  })
  await check('stops a reply to search the web, and answers from that', async () => {
    const before = (await saved()).length
    await page.type('[slowly] what is new')
    await page.click('Send')
    await page.shows('word3')
    await page.click('Search')
    const last = await waitFor('the new reply', async () => {
      const messages = await saved()
      return messages.length === before + 2 && messages.at(-1).content.includes('Hello from mock') && messages.at(-1)
    })
    must(last.toolCalls?.length === 1 && last.toolCalls[0].ok && last.toolCalls[0].argumentsJson.includes('from the model'), last)
    must(!(await page.call('chat.get', id)).tools.includes('web_search'), 'web search was left on')
  })
  await check('searches for a model that answers without searching', async () => {
    const last = await reply('[stubborn] what is new', 'Search')
    must(last.toolCalls?.length === 1 && last.toolCalls[0].ok && last.toolCalls[0].argumentsJson.includes('[stubborn] what is new'), last)
  })
  await check('searches on Auto when a message needs it, and only then', async () => {
    await page.click('Settings')
    await page.run(() => [...document.querySelectorAll('label')].find((l) => l.textContent.trim() === 'Auto').click())
    await waitFor('Auto', async () => (await page.call('chat.get', id)).tools.includes('web_search:auto'))
    await page.click('Hide settings')
    const needed = await reply('[needs search] what is new')
    must(needed.toolCalls?.length === 1 && needed.toolCalls[0].ok && needed.toolCalls[0].reason, needed)
    await page.shows('Searched by Auto')
    web.served = 0
    const not = await reply('hello again')
    must(!not.toolCalls && web.served === 0, not)
  })
  await check('stops the server when it closes', async () => {
    const { pid } = await page.call('server.status')
    must(existsSync(`/proc/${pid}`), 'the server was not running')
    await session.close()
    await waitFor('llama-server to end', () => !existsSync(`/proc/${pid}`), 5000)
  })
  await check('opens the chat after a restart', async () => {
    const again = await session.start()
    const opened = await again.call('chat.get', id)
    must(opened?.messages.some((m) => String(m.content).includes('Hello from mock')), opened)
    await again.shows('Say hello from the smoke test')
  })
  // `kill`, Ctrl+C and a closed terminal; a logout can send two at once.
  for (const signals of [['SIGTERM'], ['SIGINT'], ['SIGTERM', 'SIGHUP']]) {
    await check(`stops the server on ${signals.join(' and ')}`, async () => {
      if (session.app.exitCode !== null || session.app.signalCode !== null) await session.start()
      await session.page.call('server.start', LAUNCH)
      await session.serverReady()
      const { app } = session
      const ended = new Promise((done) => app.once('exit', (code, signal) => done(signal ?? code)))
      for (const signal of signals) app.kill(signal)
      const how = await Promise.race([ended, delay(10000, 'nothing after 10 s')])
      const left = await session.processes()
      must(how === 0 && left.length === 0, `the app ended with ${how}, leaving ${left.length} programs running`)
    })
  }
}

/** A finished edit run, as the app leaves one: its journal, its copy and what the copy started from. */
async function seedCodingRun(session) {
  const { data, project } = session
  const git = (...argv) => execFileSync('git', ['-C', project, ...argv], { stdio: ['ignore', 'pipe', 'pipe'] }).toString().trim()
  const original = 'hello workspace\n'
  await writeFile(join(project, 'note.txt'), original)
  git('init', '-q', '-b', 'main')
  git('config', 'user.name', 'Smoke Test')
  git('config', 'user.email', 'smoke@example.invalid')
  git('config', 'commit.gpgsign', 'false')
  git('add', '.')
  git('commit', '-qm', 'start')

  const run = '11111111-2222-4333-8444-000000000001'
  const copy = join(data, 'coding/workspaces', run)
  await mkdir(copy, { recursive: true })
  await mkdir(`${copy}.undo`)
  await writeFile(join(copy, 'note.txt'), 'changed by the run\n')
  const files = { 'note.txt': createHash('sha256').update(original).digest('hex') }
  await writeFile(join(copy, '.lowerbeam-baseline.json'), JSON.stringify({ projectRoot: project, files, createdAt: 1 }))
  const now = Date.now()
  const events = [
    { type: 'run.started', task: 'Change the note', model: 'fake', projectRoot: project, grantRoot: copy, mode: 'edit' },
    { type: 'run.finished', outcome: 'answered', answer: 'Done.', rounds: 1, ms: 1, denials: 0, tokens: { promptTokens: 1, predictedTokens: 1 } }
  ]
  await writeFile(
    join(data, 'coding', `${run}.jsonl`),
    events.map((event, i) => `${JSON.stringify({ v: 1, run, seq: i + 1, ts: now - 1000 + i, ...event })}\n`).join('')
  )
  return { run, git, original, note: () => readFileSync(join(project, 'note.txt'), 'utf8') }
}

async function commands(session, check, web, { run, git, original, note }) {
  const { page } = session

  await check('searches the web', async () => {
    const found = await page.call('tools.run', 'web_search', { query: 'q' })
    must(found.ok && JSON.stringify(found).includes('example.com'), found)
  })
  await check('will not read a page on this machine', async () => {
    must((await page.call('tools.run', 'fetch_page', { url: `${web.url}/feed` })).ok === false, 'it was read')
  })
  await check('finds an app update', async () => {
    await page.call('update.setEnabled', false)
    await page.call('update.setEnabled', true)
    const update = await page.call('update.check')
    must(update.phase === 'available' && update.version === '999.0.0', update)
  })
  const opened = () => (existsSync(session.opened) ? readFileSync(session.opened, 'utf8').trim().split('\n') : [])
  await check('says by itself that an update is out, and opens links in the browser', async () => {
    await page.shows('Lowerbeam 999.0.0 is available')
    const follow = (href) =>
      page.run((href) => {
        const link = Object.assign(document.createElement('a'), { href })
        document.body.append(link)
        link.click()
        link.remove()
      }, href)
    await follow('https://example.com/page')
    await waitFor('the browser', () => opened().includes('https://example.com/page'))
    await follow(`${web.url}/held`)
    await page.shows('Don’t open')
    must(!opened().some((url) => url.includes('/held')), 'a link to this computer was opened unasked')
    await page.click('Open in your browser')
    await waitFor('the browser', () => opened().includes(`${web.url}/held`))
  })
  await check('runs MCP tools over stdio and HTTP, once approved', async () => {
    await page.call('mcp.save', [
      { id: 'web', name: 'Web', command: `${web.url}/mcp`, args: [], enabled: true },
      { id: 'mock', name: 'Mock', command: session.mcp, args: [], enabled: true }
    ])
    const refused = await page.call('tools.run', 'web__say', {}, false)
    must(!refused.ok, 'it ran without approval')
    const http = await page.call('tools.run', 'web__say', {}, true)
    must(http.ok && http.content.includes('hello over http'), http)
    const stdio = await page.call('tools.run', 'mock__echo', { text: 'over stdio' }, true)
    must(stdio.ok && stdio.content.includes('over stdio'), stdio)
  })

  await check('switches an MCP server off and on, and removes one', async () => {
    const http = { id: 'web', name: 'Web', command: `${web.url}/mcp`, args: [], enabled: true }
    const mock = { id: 'mock', name: 'Mock', command: session.mcp, args: [], enabled: false }
    await page.call('mcp.save', [http, mock])
    must((await session.processes()).every((p) => !p.command.includes('mock-mcp')), 'it is still running')
    await page.call('mcp.save', [http, { ...mock, enabled: true }])
    must((await page.call('tools.run', 'mock__echo', { text: 'again' }, true)).ok, 'it did not come back')
    await page.call('mcp.save', [{ ...mock, enabled: true }])
    must((await page.call('mcp.list')).states.length === 1, 'it was not removed')
    await page.call('mcp.save', [http, { ...mock, enabled: true }])
  })

  await check('says so when an MCP server crashes, and starts it again', async () => {
    const { configs } = await page.call('mcp.list')
    const crashed = await page.call('tools.run', 'mock__echo', { text: 'crash' }, true)
    must(!crashed.ok && crashed.content.includes('stopped by itself (exit code 3)'), crashed)
    const state = (await page.call('mcp.list')).states.find((s) => s.id === 'mock')
    must(state.status === 'failed' && state.log.includes('out of luck'), state)
    must(!(await page.call('tools.list')).some((tool) => tool.name === 'mock__echo'), 'its tools are still offered')
    await page.call('mcp.save', configs.map((c) => (c.id === 'mock' ? { ...c, enabled: false } : c)))
    await page.call('mcp.save', configs)
    must((await page.call('tools.run', 'mock__echo', { text: 'back' }, true)).ok, 'it did not come back')
  })

  await check('lets go of a web MCP server while offline', async () => {
    const online = async () => (await page.call('tools.list')).some((tool) => tool.name === 'web__say')
    must(await online(), 'it was not connected')
    await page.call('network.setOffline', true)
    must(!(await online()) && !(await page.call('tools.run', 'web__say', {}, true)).ok, 'it is still connected')
    must((await page.call('tools.run', 'mock__echo', { text: 'local' }, true)).ok, 'the local one stopped too')
    await page.call('network.setOffline', false)
    await waitFor('it to come back', online)
  })

  // Calls that wait must not hold up calls that do not.
  const during = (slow, count, slowParams, quick) =>
    page.run(async (slowParams, count, quick) => {
      window.smokeAnswers = 0
      const all = Array.from({ length: count }, () =>
        window.llama.tools.run(...slowParams).then((r) => {
          window.smokeAnswers++
          return r.ok
        })
      )
      await new Promise((done) => setTimeout(done, 100))
      const before = window.smokeAnswers
      const start = performance.now()
      const [group, fn] = quick.split('.')
      await window.llama[group][fn]()
      const ms = Math.round(performance.now() - start)
      return { ms, before, ok: (await Promise.all(all)).every(Boolean) }
    }, slowParams, count, quick).catch(async (err) => {
      throw new Error(`${slow}: ${err.message}; the page has ${await page.evaluate('window.smokeAnswers')} of ${count} answers, the web server gave ${web.served}`)
    })
  await check('shows MCP settings while a tool runs', async () => {
    const got = await during('a slow tool', 1, ['web__say', {}, true], 'mcp.list')
    must(got.ok && got.before === 0 && got.ms < 500, got)
  })
  await check('answers during 60 slow searches', async () => {
    await page.call('search.setBackend', `${web.url}/slow`)
    web.served = 0
    const got = await during('60 searches', 60, ['web_search', { query: 'q' }], 'server.status')
    must(got.ok && got.before === 0 && got.ms < 500, got)
  })

  await check('reads the machine, models and settings', async () => {
    must((await page.call('machine.profile')).ramBytes > 0, 'no memory')
    must((await page.call('binary.select', session.llama)).path === session.llama, 'another llama.cpp was selected')
    must((await page.call('binary.devices')).length > 0, 'no devices')
    const quiet = [
      ['gpu.sensors'], ['binary.list'], ['models.list'], ['models.rescan'], ['models.fit', LAUNCH.modelPath],
      ['coding.sandbox'], ['coding.capability', null], ['coding.capabilityOf', LAUNCH.modelPath],
      ['localApi.lanAddresses'], ['official.managed'], ['official.update'], ['data.usage'], ['data.setRetention', 30]
    ]
    for (const [method, ...params] of quiet) {
      await page.call(method, ...params).catch((err) => { throw new Error(`${method}: ${err.message}`) })
    }
  })
  await check('says why it refuses', async () => {
    const refused = [
      [/not in the model library/, 'models.remove', '/nope'],
      [/Choose the Vulkan/, 'official.install', { backend: 'nope', channel: 'pinned' }],
      [/No official build/, 'official.remove'],
      [/no longer exists/, 'chat.export', 'nope', 'md'],
      [/Start a model/, 'coding.measure', null],
      [/Hugging Face/, 'downloads.start', '../x', 'y', 1]
    ]
    for (const [reason, method, ...params] of refused) {
      const said = await page.refusal(method, ...params)
      must(reason.test(said), `${method} said “${said}”`)
    }
  })

  await check('checks, starts and stops llama.cpp', async () => {
    must((await page.call('binary.healthCheck', LAUNCH.modelPath, 0)).ok, 'the health check failed')
    const { pid } = await page.call('server.start', LAUNCH)
    await session.serverReady()
    must((await page.call('profiles.confirm')) > 0, 'no speed was measured')
    must((await page.call('server.stop')).phase === 'stopped', 'it did not stop')
    must(!existsSync(`/proc/${pid}`), `process ${pid} is still running`)
  })
  await check('starts a router, and loads the model asked for', async () => {
    const models = [LAUNCH, { ...LAUNCH, modelPath: '/fake/tools.gguf' }]
    await page.call('server.startRouter', { models, modelsMax: 1 })
    await session.serverReady()
    const { router } = await page.call('server.status')
    must(router?.models.length === 2, router)
    const loaded = await page.call('server.ensureModel', 'tools')
    must(loaded.state === 'loaded' && loaded.contextPerSlot === 1005 && loaded.supportsTools, loaded)
    // A router refuses a request that does not name its model.
    const { id } = await page.call('coding.start', { projectRoot: session.project, task: 'Say what is in here', mode: 'inspect', model: 'tools' })
    const end = await waitFor('the run in a router', async () => (await page.call('coding.get', id)).find((event) => event.type === 'run.finished'))
    must(end.outcome === 'answered', end)
    await page.call('coding.discard', id)
    await page.call('coding.remove', id)
    must((await page.call('server.stop')).phase === 'stopped', 'it did not stop')
  })

  await check('applies a coding run as a commit and undoes it', async () => {
    // The app answers for a run only once its list has named it.
    must((await page.call('coding.list')).runs.length === 1, 'the run is not listed')
    const changes = await page.call('coding.changes', run)
    must(changes.files[0].diff.includes('+changed by the run') && !changes.canUndo, changes)
    const applied = await page.call('coding.apply', run, { commit: { message: 'from the app', branch: 'smoke/one' } })
    must(applied.commit?.branch === 'smoke/one' && git('log', '-1', '--format=%s') === 'from the app', applied)
    must(note() === 'changed by the run\n', 'the project was not changed')
    const undone = await page.call('coding.undo', run)
    must(undone.reverted.length === 1 && undone.conflicts.length === 0 && note() === original, undone)
  })
  await check('undoes a run from the Coding tab', async () => {
    await page.call('coding.apply', run, {})
    await page.click('Coding')
    await page.click('Change the note')
    await page.shows('applied to the project', '+changed by the run')
    await page.click('Undo')
    await page.shows('Apply to project')
    must(note() === original, 'the project was not restored')
  })
  await check('reads a project in a coding run, and nothing outside it', async () => {
    await writeFile(join(session.root, 'secret.txt'), 'kept-from-the-model\n')
    await symlink(join(session.root, 'secret.txt'), join(session.project, 'leak.txt'))
    await page.call('server.start', LAUNCH)
    await session.serverReady()
    const finish = async (task) => {
      const { id } = await page.call('coding.start', { projectRoot: session.project, task, mode: 'inspect' })
      return waitFor(`“${task}” to finish`, async () => {
        const events = await page.call('coding.get', id)
        return events.find((event) => event.type === 'run.finished')
      })
    }
    const read = await finish('Read note.txt')
    must(read.answer.includes('hello workspace'), read)
    for (const task of ['Read ../secret.txt', 'Read leak.txt']) {
      const end = await finish(task)
      must(end.denials > 0 && !end.answer.includes('kept-from-the-model'), end)
    }
    await page.call('server.stop')
  })
  await check('deletes coding runs and chats', async () => {
    await page.call('coding.discard', run)
    await page.call('coding.remove', run)
    await page.call('data.deleteRuns')
    await page.call('data.deleteConversations')
    must((await page.call('coding.list')).runs.length === 0, 'runs are left')
  })
}

async function deleteEverything(session, check) {
  const { data, page, project } = session
  const storage = join(session.env.XDG_DATA_HOME, 'dev.lowerbeam.tauri')
  const secret = 'private-e41c7'
  const model = join(data, 'my-models', 'mine.gguf')
  await check('deletes all app data and starts as new', async () => {
    await page.call('server.start', LAUNCH)
    await session.serverReady()
    const { pid } = await page.call('server.status')
    await page.type(`A ${secret} for the smoke test`)
    await page.click('Send')
    await page.shows('Hello from mock')
    await page.run((value) => localStorage.setItem('smoke', value), secret)
    await waitFor('the browser storage', () => existsSync(join(storage, 'localstorage')))
    await writeFile(join(data, 'settings.json.corrupt.bak'), secret)
    await mkdir(join(data, 'my-models'))
    await writeFile(model, 'mine')
    await writeFile(join(project, 'mine.txt'), 'mine')
    // A reply is still being written when everything goes.
    await page.type(`[slowly] ${secret}`)
    await page.click('Send')
    await page.shows('word3')
    // The answer is lost if the window goes first.
    page.call('data.deleteAll').catch(() => {})
    const fresh = await session.restarted()
    await fresh.shows('All app data was deleted')
    must(!existsSync(`/proc/${pid}`), 'llama-server is still running')
    const chats = await fresh.call('chat.list')
    must(chats.length === 0, chats)
    must((await fresh.run(() => localStorage.getItem('smoke'))) === null, 'the browser storage is still there')
    must((await fresh.call('binary.info')).path !== session.llama, 'the old settings are still in use')
    must(existsSync(model) && existsSync(join(project, 'mine.txt')), 'it deleted something that is not its own')
  })
  await check('keeps none of it on disk', async () => {
    const holding = []
    for (const root of [data, storage]) {
      for (const entry of await readdir(root, { recursive: true, withFileTypes: true }).catch(() => [])) {
        const path = join(entry.parentPath, entry.name)
        if (entry.isFile() && readFileSync(path).includes(secret)) holding.push(path)
      }
    }
    must(holding.length === 0, holding)
  })
  await check('does it once', async () => {
    await session.page.call('network.setOffline', true)
    await session.close()
    const again = await session.start()
    await again.shows('Offline')
    must(!(await again.text()).includes('All app data was deleted'), 'it deleted everything again')
  })
}

// ---------------------------------------------------------------- main

let cleaning
/** Undo everything once, newest first, however many ways the script is ending. */
function cleanUp() {
  cleaning ??= (async () => {
    for (const clean of cleanups.reverse()) {
      await Promise.resolve().then(clean).catch((err) => console.error(`cleaning up: ${err.message}`))
    }
  })()
  return cleaning
}
for (const signal of ['SIGINT', 'SIGTERM']) process.once(signal, () => cleanUp().finally(() => process.exit(130)))

if (!existsSync(binary)) {
  console.error(`There is no app at ${binary}. Build it with \`npx tauri build --no-bundle\`.`)
  process.exit(1)
}

try {
  const web = await startWeb()
  const shared = { web, display: await startDisplay() }
  const settings = (session) => ({ binaryPath: session.llama, searxngUrl: `${web.url}/fast` })
  await scenario('first run', shared, { prepare: refuseTheSandbox, body: firstRun })
  await scenario('chat', shared, { settings, body: (session, check) => chat(session, check, web) })
  await scenario('commands', shared, {
    settings,
    // The app reads its coding runs when it starts.
    prepare: seedCodingRun,
    body: (session, check, seeded) => commands(session, check, web, seeded)
  })
  await scenario('delete all app data', shared, { settings, body: deleteEverything })
  if (spawnSync('mutter', ['--version'], { stdio: 'ignore' }).status === 0) {
    await scenario('on Wayland', shared, { settings, prepare: (session) => session.useWayland(), body: onWayland })
  } else console.log('\non Wayland\n  skipped: needs mutter')
} finally {
  await cleanUp()
}
console.log(failures ? `\n${failures} failed` : '\nAll passed')
process.exit(failures ? 1 : 0)
