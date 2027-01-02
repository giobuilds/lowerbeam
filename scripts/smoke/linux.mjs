#!/usr/bin/env node
/**
 * Runs the built Linux app and checks that it works: `npm run test:app`. What it
 * checks is in checks.mjs, which windows.mjs uses too.
 *
 * The unit suites check the window and the Rust side apart. This starts the
 * real binary, clicks in the real window and calls commands through
 * `window.llama`, so a command that hangs, an argument the two sides name
 * differently or a tab that does not paint fails here.
 *
 *   node scripts/smoke/linux.mjs [--artifacts dir] [path to the binary]
 *   node scripts/smoke/linux.mjs --package <folder an unpacked .deb is in>
 *
 * The second one only checks the llama.cpp inside the package, with a model of
 * 100 KB that really runs.
 *
 * Needs Linux with Xvfb, dbus-daemon, bubblewrap, git and python3. With mutter
 * it also starts the app on a Wayland desktop. It opens no window on your
 * desktop, uses a temporary data folder, and talks only to the stand-ins it
 * starts on this machine: a fake llama.cpp, an MCP server and a web server.
 * On a failure, `--artifacts` keeps a screenshot and the app's stderr.
 */
import { execFileSync, spawn, spawnSync } from 'node:child_process'
import { existsSync, readFileSync, readlinkSync, realpathSync } from 'node:fs'
import { chmod, copyFile, readdir, stat, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { tinyModel } from '../tiny-model.mjs'
import * as shared from './checks.mjs'
import { LAUNCH, cleanUp, cleanups, failed, fixtures, freePort, must, repo, runAll, scenario, startWeb, waitFor } from './checks.mjs'

const args = process.argv.slice(2)
const flag = args.indexOf('--artifacts')
const artifacts = flag >= 0 ? resolve(args.splice(flag, 2)[1] ?? 'smoke-artifacts') : null
const packaged = args[0] === '--package' ? resolve(args.splice(0, 2)[1] ?? 'package') : null
const binary = packaged ? join(packaged, 'usr/bin/lowerbeam') : resolve(args[0] ?? join(repo, 'src-tauri/target/release/lowerbeam'))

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

// ---------------------------------------------------------------- helpers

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

/** Xvfb on a display number it picks itself. */
async function startDisplay() {
  const xvfb = helper('Xvfb', ['-displayfd', '3', '-screen', '0', '1280x900x24', '-nolisten', 'tcp'], {
    stdio: ['ignore', 'ignore', 'ignore', 'pipe']
  })
  return `:${await firstLine(xvfb, xvfb.stdio[3], 'Xvfb')}`
}

// ---------------------------------------------------------------- the window

/** The page, through WebKit's remote inspector. */
class Page extends shared.Page {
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

  async screenshot() {
    const { dataURL } = await this.send('Page.snapshotRect', { x: 0, y: 0, width: 1280, height: 860, coordinateSystem: 'Viewport' })
    return Buffer.from(dataURL.split(',')[1], 'base64')
  }
}

// ---------------------------------------------------------------- the app

/** One home folder, on a display and a bus of the test's own. */
class Session extends shared.Session {
  artifacts = artifacts
  expectedStderr = EXPECTED_STDERR

  static async create(name, { display, web }, settings) {
    const session = new Session()
    await session.setUp(name, tmpdir(), settings)
    const home = await session.folder('home')
    // With no desktop portal on the bus, the save window is zenity: this one
    // answers at once, with the name it was offered.
    const bin = await session.folder('bin')
    await writeFile(join(bin, 'zenity'), `#!/bin/sh\nwhile [ $# -gt 0 ]; do case "$1" in --filename) name=$2 ;; --filename=*) name=\${1#*=} ;; esac; shift; done\necho "${session.saved}/$(basename "$name")"\n`)
    await chmod(join(bin, 'zenity'), 0o755)
    // And the browser only writes down what it was asked to open.
    session.opened = join(session.root, 'opened')
    await writeFile(join(bin, 'xdg-open'), `#!/bin/sh\necho "$1" >> "${session.opened}"\n`)
    await chmod(join(bin, 'xdg-open'), 0o755)
    // The recorder of the desktop's sound: what was said, as fast as it was spoken, and then silence for as long as it runs.
    await writeFile(join(session.root, 'said.raw'), shared.tone())
    await writeFile(join(bin, 'parec'), `#!/bin/sh\ncat "${join(session.root, 'said.raw')}" /dev/zero | while sleep 0.1; do head -c 3200; done\n`)
    await chmod(join(bin, 'parec'), 0o755)
    const runtime = await session.folder('runtime')
    session.llama = join(session.root, 'llama')
    session.mcp = join(session.root, 'mock-mcp.sh')
    // Every desktop has its turn. None of them is running, so nothing can fill the screen.
    const [desktop, look] = { 'first run': ['ubuntu:GNOME', 'gnome'], chat: ['KDE', 'kde'] }[name] ?? ['XFCE', 'neutral']
    session.look = look
    await copyFile(join(fixtures, 'fake-llama.sh'), session.llama)
    await copyFile(join(fixtures, 'mock-mcp.sh'), session.mcp)
    await chmod(session.llama, 0o755)
    await chmod(session.mcp, 0o755)
    await session.saveSettings()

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
      DISPLAY: display,
      DBUS_SESSION_BUS_ADDRESS: await firstLine(dbus, dbus.stdout, 'dbus-daemon'),
      XDG_CURRENT_DESKTOP: desktop,
      LOWERBEAM_DATA_DIR: session.data,
      LOWERBEAM_UPDATE_URL: `${web.url}/feed`,
      LOWERBEAM_PROFILES_URL: `${web.url}/profiles`,
      LOWERBEAM_HUGGING_FACE_URL: web.url,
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
    session.storage = join(session.env.XDG_DATA_HOME, 'dev.lowerbeam.tauri')
    session.pageStorage = join(session.storage, 'localstorage')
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

  /** The save window is one that answers itself. */
  saving(_, how) {
    return how()
  }

  /** A bubblewrap that is there and may not start a box, as on Ubuntu 24.04. */
  async refuseTheSandbox() {
    const bwrap = join(this.root, 'bin', 'bwrap')
    await writeFile(bwrap, '#!/bin/sh\n[ "$1" = --version ] && echo "bubblewrap 0.9.0" && exit\necho "bwrap: setting up uid map: Permission denied" >&2\nexit 1\n')
    await chmod(bwrap, 0o755)
    this.sandboxReason = ['setting up uid map: Permission denied', 'See Requirements in the README']
  }

  async mustBePrivate(paths) {
    for (const path of paths) {
      const { mode } = await stat(path)
      must((mode & 0o077) === 0, `${path} is ${(mode & 0o777).toString(8)}`)
    }
  }
}

// ---------------------------------------------------------------- scenarios

/** `kill`, Ctrl+C and a closed terminal; a logout can send two at once. */
async function signals(session, check) {
  for (const sent of [['SIGTERM'], ['SIGINT'], ['SIGTERM', 'SIGHUP']]) {
    await check(`stops the server on ${sent.join(' and ')}`, async () => {
      if (session.app.exitCode !== null || session.app.signalCode !== null) await session.start()
      await session.page.call('server.start', LAUNCH)
      await session.serverReady()
      const { app } = session
      const ended = new Promise((done) => app.once('exit', (code, signal) => done(signal ?? code)))
      for (const signal of sent) app.kill(signal)
      const how = await Promise.race([ended, delay(10000, 'nothing after 10 s')])
      const left = await session.processes()
      must(how === 0 && left.length === 0, `the app ended with ${how}, leaving ${left.length} programs running`)
    })
  }
}

async function onWayland(session, check) {
  await check('saves a PDF', async () => {
    const path = await session.page.call('chat.savePdf', 'plan.pdf', '<h1>The plan</h1><p>Step one.</p>')
    must(readFileSync(path).subarray(0, 5).toString() === '%PDF-', 'that is not a PDF')
  })
}

/** A home folder without a llama.cpp, as most people's is on the first start. */
async function included(session, check) {
  const { page } = session
  const inside = join(packaged, 'usr/lib/Lowerbeam/llama.cpp/llama')
  await check('opens the setup on the first start', () => shared.skipSetup(page))
  await check('uses the llama.cpp in the package, and lets another be downloaded', async () => {
    const { tag } = JSON.parse(readFileSync(join(repo, 'src-tauri/linux/llama.json'), 'utf8'))
    const found = await page.call('binary.info')
    must(found.path === inside && found.version.includes(`build ${tag.slice(1)}`), `${found.path} ${found.version}`)
    const told = await page.call('official.bundled')
    must(told?.path === inside && !told.only, told)
    await page.goTo('Models')
    await page.shows('Included with Lowerbeam')
    await page.click('llama.cpp options')
    await page.shows('Download official build')
    // An AppImage is in another folder at every start, so it must not be written down.
    await page.call('binary.select', inside)
    must(!JSON.parse(readFileSync(join(session.data, 'settings.json'), 'utf8')).binaryPath, 'its path was saved')
  })
  await check('answers with it', async () => {
    const modelPath = join(session.root, 'tiny.gguf')
    await writeFile(modelPath, tinyModel())
    await page.call('server.start', { ...LAUNCH, modelPath, contextSize: 512 })
    await session.serverReady()
    const { port, apiKey } = await page.call('server.status')
    const body = JSON.stringify({ messages: [{ role: 'user', content: 'Hello' }], max_tokens: 8, ignore_eos: true })
    const ask = (headers) => fetch(`http://127.0.0.1:${port}/v1/chat/completions`, { method: 'POST', headers, body })
    // The port is automatic and no key is set, so this launch has its own.
    const { status } = await ask({})
    must(status === 401, `a program without the key was answered with ${status}`)
    const { usage } = await ask({ authorization: `Bearer ${apiKey}` }).then((res) => res.json())
    must(usage?.completion_tokens === 8, usage ?? 'no answer')
    await page.call('server.stop')
  })
  await check('uses a llama.cpp of your own once you choose it', async () => {
    must((await page.call('binary.select', session.llama)).path === session.llama, 'it was not selected')
    must((await page.call('binary.info')).path === session.llama, 'the included one is still used')
  })
}

// ---------------------------------------------------------------- main

for (const signal of ['SIGINT', 'SIGTERM']) process.once(signal, () => cleanUp().finally(() => process.exit(130)))

if (!existsSync(binary)) {
  console.error(`There is no app at ${binary}. Build it with \`npx tauri build --no-bundle\`.`)
  process.exit(1)
}

try {
  const web = await startWeb()
  const display = await startDisplay()
  const create = (name, settings) => Session.create(name, { display, web }, settings)
  if (packaged) await scenario('With only the llama.cpp in the package', create, { body: included })
  else {
    await runAll(create, web, signals)
    if (spawnSync('mutter', ['--version'], { stdio: 'ignore' }).status === 0) {
      await scenario('on Wayland', create, { prepare: (session) => session.useWayland(), body: onWayland })
    } else console.log('\non Wayland\n  skipped: needs mutter')
  }
} finally {
  await cleanUp()
}
console.log(failed() ? `\n${failed()} failed` : '\nAll passed')
process.exit(failed() ? 1 : 0)
