/**
 * What the app is asked to do on every system it runs on, and what the tests
 * of each system need for that. linux.mjs and windows.mjs start the app, reach
 * into its window and answer for the desktop, each in its own way; what is
 * checked is the same, so it is written once.
 */
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { existsSync, readFileSync } from 'node:fs'
import { mkdir, mkdtemp, readdir, rm, symlink, writeFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import { createServer as createSocket } from 'node:net'
import { basename, dirname, join, resolve } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { tinyModel } from '../tiny-model.mjs'

export const repo = resolve(dirname(fileURLToPath(import.meta.url)), '../..')
export const fixtures = join(repo, 'src-tauri/tests/fixtures')

export const LAUNCH = {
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

export function must(ok, why) {
  if (!ok) throw new Error(typeof why === 'string' ? why : JSON.stringify(why))
}

export async function waitFor(what, fn, timeoutMs = 20000) {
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

/** What to undo when the script ends, however it ends. */
export const cleanups = []

let cleaning
/** Undo everything once, newest first, however many ways the script is ending. */
export function cleanUp() {
  cleaning ??= (async () => {
    for (const clean of cleanups.reverse()) {
      await Promise.resolve().then(clean).catch((err) => console.error(`cleaning up: ${err.message}`))
    }
  })()
  return cleaning
}

export function freePort() {
  return new Promise((done) => {
    const socket = createSocket().listen(0, '127.0.0.1', () => {
      const { port } = socket.address()
      socket.close(() => done(port))
    })
  })
}

export function isRunning(pid) {
  try {
    process.kill(pid, 0)
    return true
  } catch (err) {
    return err.code === 'EPERM'
  }
}

/** What the stand-ins for a microphone hear: three seconds of a tone, in 16-bit samples, 16000 a second. */
export function tone() {
  const sound = Buffer.alloc(3 * 32000)
  for (let i = 0; i < sound.length / 2; i++) sound.writeInt16LE(Math.round(Math.sin(i * 0.2) * 4000), i * 2)
  return sound
}

/** Someone with less memory than any computer that runs this has shared the test model. */
const SHARED = {
  processor: 'AMD Ryzen 5 5600', graphics: 'Test GPU', graphicsGb: null, memoryGb: 1, system: 'Linux', file: 'tiny.gguf', bytes: tinyModel().length, repo: 'someone/tiny-GGUF',
  build: 11429, backend: 'Vulkan', gpuLayers: 3, context: 512, cacheTypeK: 'q8_0', cacheTypeV: 'q8_0', flashAttn: true, parallel: 2, cpuMoeLayers: 0, images: null,
  speculative: 'off', extraFlags: [], speed: 41.2
}

/** What Hugging Face has: one model that fits the test graphics card, and one that fits no computer. */
const FOUND = {
  'someone/small-GGUF': { 'mmproj-small-F16.gguf': 6e8, 'small-Q4_K_M.gguf': 2.6e9, 'small-Q8_0.gguf': 4.7e9, 'small-F16.gguf': 8.8e9 },
  'someone/huge-GGUF': { 'huge-Q4_K_M.gguf': 9e14 }
}

/** Stands in for Hugging Face, the update feed, the shared profiles, a SearXNG instance and an HTTP MCP server. */
export async function startWeb() {
  const web = { served: 0, called: 0, browsed: [] }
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
    if (req.url.startsWith('/profiles')) body = { schema: 1, profiles: [SHARED, { file: '../not/a/profile' }] }
    if (req.url.startsWith('/api/models?')) body = Object.keys(FOUND).map((id, i) => ({ id, downloads: 1_200_000 / (i + 1), likes: 7, gated: false }))
    const [, listed] = req.url.match(/^\/api\/models\/(.+)\/tree\//) ?? []
    if (listed) body = Object.entries(FOUND[listed] ?? {}).map(([path, size]) => ({ type: 'file', path, size }))
    if (listed || req.url.includes('/resolve/')) web.browsed.push(req.url)
    if (req.url.includes('/resolve/')) {
      const model = tinyModel()
      return res.writeHead(206, { 'content-range': `bytes 0-${model.length - 1}/${model.length}` }).end(model)
    }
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
        web.called++
        await delay(1000)
        res.setHeader('content-type', 'text/event-stream')
        return res.end(`event: message\ndata: ${JSON.stringify(body)}\n\n`)
      }
    }
    if (req.url.startsWith('/slow')) await delay(1000)
    if (req.url.startsWith('/held')) await web.held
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

/** The app's page. Each system has its own way to `evaluate` in it and to take a `screenshot`. */
export class Page {
  slots = 0

  /**
   * Run a function in the page and wait for what it returns. It is sent as
   * text, so it sees only its arguments. The inspector does not wait for a
   * promise, so the page keeps the answer until it is collected.
   */
  async run(fn, ...params) {
    const slot = `smoke${++this.slots}`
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

  /** Click the button whose text is, or else starts with, or else contains `label`. An icon has only its label. */
  click(label) {
    return waitFor(`a “${label}” button`, () => this.run((wanted) => {
      const buttons = [...document.querySelectorAll('button')].filter((b) => !b.disabled)
      const text = (b) => b.textContent.trim()
      const button =
        buttons.find((b) => text(b) === wanted) ??
        buttons.find((b) => text(b).startsWith(wanted)) ??
        buttons.find((b) => text(b).includes(wanted)) ??
        buttons.find((b) => b.getAttribute('aria-label') === wanted)
      button?.click()
      return Boolean(button)
    }, label))
  }

  /** Opens a page from the column on the left. The ones beside Chat and Work are behind Settings. */
  goTo(name) {
    return waitFor(`the ${name} page`, () => this.run((wanted) => {
      const buttons = [...document.querySelectorAll('nav[aria-label="Main"] button, [role=banner] nav button')]
      const to = buttons.find((b) => b.textContent.trim().split(',')[0] === wanted)
      ;(to ?? buttons.find((b) => b.getAttribute('aria-label') === 'Settings'))?.click()
      return Boolean(to)
    }, name))
  }

  type(text, where = 'textarea') {
    return this.run((value, field) => {
      const area = document.querySelector(field)
      Object.getOwnPropertyDescriptor(Object.getPrototypeOf(area), 'value').set.call(area, value)
      area.dispatchEvent(new Event('input', { bubbles: true }))
    }, text, where)
  }

  /** Click the first thing `selector` finds, once it is there, of those that say `text` if that is given. */
  press(selector, text) {
    return waitFor(`${text ?? 'something'} at ${selector}`, () => this.run((where, wanted) => {
      const found = [...document.querySelectorAll(where)].find((it) => !it.disabled && (wanted === null || it.textContent.trim() === wanted))
      found?.click()
      return Boolean(found)
    }, selector, text ?? null))
  }

  /** Open the menu of this name, for what is in it. */
  async menu(label) {
    await this.click(label)
    return this.run(() => [...document.querySelectorAll('[role=menuitem]')].map((it) => `${it.textContent.trim()}${it.disabled ? ' (off)' : ''}`).join())
  }

  /** As someone does who wants what is open to go. */
  async escape(gone) {
    await this.run(() => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })))
    await waitFor('Escape to close it', () => this.run((what) => !document.querySelector(what), gone), 3000)
  }
}

// ---------------------------------------------------------------- the app

/**
 * One data folder, which the app can be started in more than once. What each
 * system adds:
 *
 *   llama, mcp        the stand-ins for llama.cpp and an MCP server
 *   storage           where the window keeps its own data, and pageStorage the
 *                     part of it that a page writes
 *   start(), close(), restarted(), processes()
 *   saving(name, how) do what opens a save window, answer it, and give what
 *                     `how` gave
 *
 * And where the system has such a thing:
 *
 *   opened            the file that every address given to the browser goes to
 *   mustBePrivate(paths)
 *   refuseTheSandbox()  has the system refuse it, and puts in sandboxReason what
 *                     the app must say about that
 */
export class Session {
  stderr = ''

  async setUp(name, parent, settings) {
    this.name = name
    this.root = await mkdtemp(join(parent, 'lowerbeam-smoke-'))
    cleanups.push(() => rm(this.root, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 }))
    this.data = await this.folder('Lowerbeam')
    this.project = await this.folder('project')
    this.saved = await this.folder('saved')
    this.settings = settings
  }

  async folder(path) {
    await mkdir(join(this.root, path), { recursive: true })
    return join(this.root, path)
  }

  /** Once the stand-ins are there for the settings to name. */
  async saveSettings() {
    if (this.settings) await writeFile(join(this.data, 'settings.json'), JSON.stringify(this.settings(this)))
  }

  unexpectedStderr() {
    return this.stderr.split('\n').filter((line) => !this.expectedStderr.some((known) => known.test(line)))
  }

  async keepEvidence() {
    if (!this.artifacts) return
    await mkdir(this.artifacts, { recursive: true })
    const file = join(this.artifacts, this.name.replaceAll(' ', '-'))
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

/** A PDF with a line on each page. */
function pdfOf(lines) {
  const pages = lines.map((_, at) => 4 + at * 2)
  const objects = ['<</Type/Catalog/Pages 2 0 R>>', `<</Type/Pages/Count ${lines.length}/Kids[${pages.map((page) => `${page} 0 R`).join(' ')}]>>`, '<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>']
  for (const [at, line] of lines.entries()) {
    const text = `BT /F1 12 Tf 72 720 Td (${line}) Tj ET`
    objects.push(`<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Resources<</Font<</F1 3 0 R>>>>/Contents ${pages[at] + 1} 0 R>>`, `<</Length ${text.length}>>stream\n${text}\nendstream`)
  }
  let file = '%PDF-1.4\n'
  const places = objects.map((object, at) => {
    const place = file.length
    file += `${at + 1} 0 obj${object}endobj\n`
    return `${String(place).padStart(10, '0')} 00000 n \n`
  })
  const table = file.length
  return `${file}xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${places.join('')}trailer<</Size ${objects.length + 1}/Root 1 0 R>>\nstartxref\n${table}\n%%EOF`
}

// ---------------------------------------------------------------- scenarios

let failures = 0
export const failed = () => failures

/** Start the app as `create` sets it up, use it, and close it. */
export async function scenario(name, create, { settings, prepare, body }) {
  console.log(`\n${name}`)
  const session = await create(name, settings)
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
    // WebView2's helpers have taken more than five seconds on a busy machine.
    await waitFor('its programs to end', async () => (await session.processes()).length === 0, 10000).catch(async (err) => {
      throw new Error([err.message, ...(await session.processes()).map((p) => p.command)].join('\n       '))
    })
  })
  await check('wrote nothing unexpected to stderr', () => {
    const lines = session.unexpectedStderr()
    must(lines.length === 0, lines.join('\n       '))
  })
}

/** What a first start opens, and how someone who knows what they want gets past it. */
export async function skipSetup(page) {
  await page.shows('Welcome to Lowerbeam')
  await page.click('Skip setup')
  await page.shows('Brainstorm')
}

async function firstRun(session, check) {
  const { page } = session
  const included = await page.call('official.bundled')
  await check('opens the setup, and says what the computer has', async () => {
    await page.shows('Welcome to Lowerbeam')
    await page.click('Get started')
    await page.shows('Your computer', 'Processor', 'Memory', included ? 'Included with Lowerbeam' : 'official llama.cpp build')
  })
  await check('skips it, for good', async () => {
    await page.click('Skip setup')
    await page.shows('Brainstorm')
    await waitFor('that to be saved', async () => !(await page.call('setup.state')).due)
  })
  const tabs = {
    Chat: 'Brainstorm',
    Work: 'Open folder',
    Models: 'No models yet.'
  }
  for (const [tab, text] of Object.entries(tabs)) {
    await check(`paints the ${tab} tab`, async () => {
      await page.goTo(tab)
      await page.shows(text)
    })
  }
  await check('has what runs the models on the Models page, and the rest folded away', async () => {
    await page.shows('Find models', 'Engine', included ? 'Included with Lowerbeam' : 'official llama.cpp build')
    must(!(await page.run(() => document.body.innerText.includes('Several models at once'))), 'it was open already')
    await page.click('Advanced')
    await page.shows('Several models at once', 'Log')
  })
  await check('paints the Tools page', async () => {
    await page.goTo('Tools')
    await page.shows('Search documents', 'Choose folder', 'Library docs', 'Memory notes', 'MCP servers', 'SearXNG')
  })
  await check('paints the Settings page', async () => {
    await page.goTo('Settings')
    await page.shows('Theme', 'Style', 'Dictation', 'Offline', 'Local API', 'About you', 'Delete all app data', 'Report an issue', 'First-run setup')
  })
  await check('has the look of another desktop when asked, and then its own again', async () => {
    const [name, look] = session.look === 'kde' ? ['GNOME', 'gnome'] : ['KDE', 'kde']
    const wears = (wanted) => waitFor(`the look of ${wanted}`, () => page.run((one) => document.documentElement.dataset.look === one, wanted))
    await page.click(name)
    await wears(look)
    must((await page.call('frame.state')).chosen === look, 'it was not kept')
    await page.click('Automatic')
    await wears(session.look)
  })
  await check('asks before it deletes, and says what', async () => {
    await page.click('Delete all app data')
    await page.shows('Your models and projects stay')
    await page.click('Cancel')
    must(!(await page.run(() => document.querySelector('[role=dialog]'))), 'it still asks')
  })
  await check('goes back from there to Chat or Work, where it was opened from', async () => {
    for (const [from, text] of [['Work', 'Open folder'], ['Chat', 'New chat']]) {
      await page.goTo(from)
      await page.goTo('Settings')
      await page.click('Back')
      await page.shows(text)
    }
  })
  await check('has its menu in the window', async () => {
    await page.run(() => document.querySelector('button[aria-label="Menu"]').click())
    const items = await page.run(() => [...document.querySelectorAll('[role=menu] button')].map((b) => b.textContent.trim()).join())
    must(items === 'New chat,Models,Settings,Run setup again,About Lowerbeam', items)
    await page.click('About Lowerbeam')
    await waitFor('the version in view', () => page.run(() => {
      const about = document.querySelector('section[aria-label=About]')?.getBoundingClientRect()
      return Boolean(about) && about.top >= 0 && about.bottom <= innerHeight && document.body.innerText.includes('Version ')
    }))
  })
  await check('goes where the keyboard says', async () => {
    const press = (key, code) => page.run((init) => document.body.dispatchEvent(new KeyboardEvent('keydown', { ctrlKey: true, bubbles: true, cancelable: true, ...init })), { key, code })
    await press('2', 'Digit2')
    await page.shows('Open folder')
    await press('1', 'Digit1')
    await page.shows('New chat')
  })
  await check(`has the title bar of ${session.look}`, async () => {
    const gnome = session.look === 'gnome'
    const frame = await page.call('frame.state')
    const shown = await page.run(() => ({
      look: document.documentElement.dataset.look,
      buttons: [...document.querySelectorAll('[role=banner] button[aria-label]')].map((b) => b.getAttribute('aria-label')).join(),
      mica: document.documentElement.hasAttribute('data-mica'),
      paint: getComputedStyle(document.body).backgroundColor
    }))
    must(frame.look === session.look && shown.look === session.look, { frame, shown })
    must(shown.buttons === (gnome ? 'Sidebar,New chat,Local: network,Menu,Close window' : 'Local: network,Menu,Minimise,Maximise,Close window'), shown)
    // Mica is there from Windows 11 on, and the page lets it through only there.
    must(shown.mica === frame.mica && (frame.mica || !shown.paint.includes('/')), { frame, shown })
    if (gnome) {
      const column = () => page.run(() => {
        document.querySelector('[role=banner] [aria-label=Sidebar]').click()
        return new Promise((done) => setTimeout(() => done(Boolean(document.querySelector('nav[aria-label=Main]'))), 50))
      })
      must(!(await column()), 'the column is still there')
      must(await column(), 'the column did not come back')
    }
    if (!session.canFill) return
    for (const [label, maximized] of [['Maximise', true], ['Restore', false]]) {
      await waitFor(`${label} to be there`, () => page.run((name) => {
        // GNOME has no button for it: a double click on the bar does it.
        const bar = document.querySelector('[role=banner]')
        const button = bar.querySelector(`[aria-label="${name}"]`)
        if (name) button?.click()
        else bar.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true, detail: 2 }))
        return Boolean(button || !name)
      }, gnome ? null : label))
      await waitFor(`${label} to do it`, async () => (await page.call('frame.state')).maximized === maximized)
    }
  })
  // Linux is made to refuse it here. On Windows it is off where the version has no sandbox.
  const box = await page.call('coding.sandbox')
  if (!box.ok || session.refuseTheSandbox) await check('says why Build is off', async () => {
    await page.goTo('Work')
    await waitFor('the reason', () => page.run(() => {
      const why = [...document.querySelectorAll('summary')].find((s) => s.textContent.trim() === 'Build is off. Why?')
      why?.click()
      return Boolean(why)
    }))
    await page.shows(...(session.sandboxReason ?? [box.reason]))
    if (session.artifacts) {
      await mkdir(session.artifacts, { recursive: true })
      await writeFile(join(session.artifacts, 'edit-and-run-off.png'), await page.screenshot())
    }
    if (!session.opened) return
    await page.run(() => document.querySelector('details[open] a[href$="lowerbeam#requirements"]').click())
    await waitFor('the browser', () => existsSync(session.opened) && readFileSync(session.opened, 'utf8').includes('lowerbeam#requirements'))
  })
  const settings = join(session.data, 'settings.json')
  await check('goes offline from the title bar, and writes that down', async () => {
    const badge = 'button[aria-label="Local: network"]'
    await page.press(badge)
    await page.shows('Nothing is leaving this computer')
    must((await page.call('network.get')).offline === false, 'it went offline by being opened')
    await page.press('[role=dialog] [role=switch][aria-label=Offline]')
    await page.shows('Web tools and downloads are paused')
    await page.escape('[role=dialog]')
    await waitFor('settings.json', () => JSON.parse(readFileSync(settings, 'utf8')).offline === true)
  })
  if (session.mustBePrivate) await check('keeps its data private', () => session.mustBePrivate([session.data, settings]))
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
  await check('opens the settings of a chat before its first message', async () => {
    await page.click('Settings')
    await page.shows('Tools', 'Web search', 'System prompt', 'Advanced')
    await page.click('Hide settings')
  })
  await check('streams a reply and saves it', async () => {
    await page.call('server.start', LAUNCH)
    await session.serverReady()
    await page.click('Summarise')
    must((await page.run(() => document.querySelector('textarea').value)) === 'Summarise: ', 'the message was not begun')
    await page.type('Say hello from the smoke test')
    await page.click('Send')
    await page.shows('Say hello from the smoke test', 'Hello from mock', 'Thought for')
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
  const reply = async (text, search = false) => {
    const before = (await saved()).length
    await page.type(text)
    if (search) await page.click('Search')
    await page.click('Send')
    return waitFor('the reply', async () => {
      const messages = await saved()
      return messages.length === before + 2 && messages.at(-1).content && messages.at(-1)
    })
  }
  if (session.opened) await check('fills in the form when an answer is reported', async () => {
    const sent = () => (existsSync(session.opened) ? readFileSync(session.opened, 'utf8') : '')
    const report = async (include) => {
      const before = sent().length
      await page.click('Report')
      await page.shows('Report this answer', 'Include the answer')
      if (include) await page.run(() => [...document.querySelectorAll('label')].find((l) => l.textContent.startsWith('Include the answer')).click())
      await page.click('Continue on GitHub')
      const url = await waitFor('the browser', () => sent().slice(before).trim())
      await waitFor('the window to close', () => page.run(() => !document.querySelector('[role="dialog"]')))
      return new URL(url).searchParams
    }
    const without = await report(false)
    must(without.get('template') === 'answer_report.yml' && without.get('version') && !without.has('answer'), String(without))
    const whole = await report(true)
    must(whole.get('answer').includes('Hello from mock'), String(whole))
  })
  await check('writes down what is said, and sends it', async () => {
    const press = (label) => waitFor(`the ${label} button`, () => page.run((wanted) => {
      const button = document.querySelector(`button[aria-label="${wanted}"]:not(:disabled)`)
      button?.click()
      return Boolean(button)
    }, label))
    const written = () => page.run(() => document.querySelector('textarea').value)
    await press('Dictate')
    await page.shows('Talk instead of typing', 'Your voice stays on this computer', 'Download 1.0 GB')
    await page.click('Not now')
    const speech = await session.folder('Lowerbeam/speech/ggml-org/Qwen3-ASR-0.6B-GGUF')
    for (const file of ['Qwen3-ASR-0.6B-Q8_0.gguf', 'mmproj-Qwen3-ASR-0.6B-Q8_0.gguf']) await writeFile(join(speech, file), 'speech')
    await page.goTo('Settings')
    await page.shows('Qwen3-ASR 0.6B · 1.0 GB')
    await page.goTo('Chat')
    await page.type('Listen:')
    await press('Dictate')
    await page.shows('0:01')
    await press('Stop dictating')
    const said = /^Listen: I heard [\d.]+ seconds\.$/
    await waitFor('the words', async () => said.test(await written()))
    // Sent while it listens: the last words belong to the message.
    const before = (await saved()).length
    await press('Dictate')
    await page.shows('0:01')
    await page.click('Send')
    const messages = await waitFor('the reply', async () => {
      const now = await saved()
      return now.length === before + 2 && now.at(-1).content && now
    })
    must(/^Listen: I heard [\d.]+ seconds\. I heard [\d.]+ seconds\.$/.test(messages.at(-2).content), messages.at(-2).content)
    must((await page.call('dictation.state')).phase === 'idle' && (await written()) === '', 'the microphone is still on')
    await page.call('dictation.remove')
    must(!existsSync(speech), 'the speech model is still there')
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
  await check('lets the model think only as long as was chosen', async () => {
    const chip = (shown) => waitFor(`${shown} in the message box`, () => page.run((wanted) => document.querySelector('button[aria-label^="Reasoning effort"]')?.textContent === wanted, shown))
    const says = async (wanted) => {
      const last = await reply('[how long]')
      must(last.content === wanted, last)
    }
    await chip('Auto')
    await says('I think as long as I like.')
    await page.run(() => document.querySelector('button[aria-label^="Reasoning effort"]').click())
    await page.click('Low')
    await chip('Low')
    await says('I may think for 512 tokens.')
    await page.goTo('Settings')
    const pressed = () => page.run(() => document.querySelector('[role=group][aria-label="Reasoning effort"] [aria-pressed=true]').textContent)
    await waitFor('Low in Settings too', async () => (await pressed()) === 'Low')
    await page.click('Auto')
    await waitFor('Auto in Settings', async () => (await pressed()) === 'Auto')
    await page.goTo('Chat')
    await chip('Auto')
    await says('I think as long as I like.')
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
    await session.saving('plan.md', () => page.click('Download'))
    await page.shows(`Saved to ${basename(session.saved)}`)
    must(readFileSync(join(session.saved, 'plan.md'), 'utf8') === '# The plan\n\nStep **one**.\n', 'the file is not what the model wrote')
  })
  await check('has the buttons of a reply on one line, and the rest behind More', async () => {
    const row = await page.run(() => {
      const last = [...document.querySelectorAll('[role=group][aria-label=Reply]')].at(-1)
      last.querySelector('button[aria-label=More]').click()
      return { height: last.offsetHeight, buttons: [...last.querySelectorAll('button')].map((b) => b.textContent.trim() || b.ariaLabel) }
    })
    must(row.height < 30 && row.buttons.join() === 'Copy,Retry,Report,More', row)
    await page.shows('Save as file', 'Save as PDF', 'Delete')
    await page.escape('[role=menu]')
  })
  await check('exports the chat from its menu', async () => {
    const { title } = await page.call('chat.get', id)
    const name = `${title}.md`
    await page.click('More about this chat')
    await session.saving(name, () => page.click('Export as Markdown'))
    // A file saved earlier says so too, further down.
    await waitFor('it to say where', () => page.run((said) => document.querySelector('header [role=status]')?.textContent === said, `Saved to ${basename(session.saved)}`))
    must(readFileSync(join(session.saved, name), 'utf8').includes('Hello from mock'), 'the reply is not in it')
  })
  await check('changes a message that was sent, and deletes the chat from its menu', async () => {
    await page.click('New chat')
    await page.type('The first wording')
    await page.click('Send')
    const other = await waitFor('the reply', async () => {
      const newest = (await page.call('chat.list'))[0]
      const chat = newest.id !== id && await page.call('chat.get', newest.id)
      return chat && chat.messages.at(-1)?.role === 'assistant' && chat.messages.at(-1).content && chat.id
    })
    await page.press('main button', 'Edit')
    const box = 'textarea[aria-label="Edit message"]'
    await waitFor('the box', () => page.run((it) => document.querySelector(it)?.value === 'The first wording', box))
    await page.type('The second wording', box)
    await page.press('main button', 'Send')
    await waitFor('the new reply', async () => {
      const { messages } = await page.call('chat.get', other)
      return messages.length === 2 && messages[0].content === 'The second wording' && messages[1].content
    })
    await page.click('More about this chat')
    await page.press('[role=menuitem]', 'Settings')
    await page.shows('System prompt')
    const items = await page.menu('More about this chat')
    must(items === 'Hide settings,Export as Markdown,Export as JSON,Compact (off),Delete', items)
    await page.press('[role=menuitem]', 'Hide settings')
    await page.click('More about this chat')
    await page.press('[role=menuitem]', 'Delete')
    await page.shows('Delete this chat?', 'It cannot be brought back.')
    await page.press('[aria-modal] button', 'Cancel')
    must(await page.call('chat.get', other), 'it is gone all the same')
    await page.click('More about this chat')
    await page.press('[role=menuitem]', 'Delete')
    await page.press('[aria-modal] button', 'Delete')
    await waitFor('the chat to go', async () => !(await page.call('chat.list')).some((chat) => chat.id === other))
    // The one before it is open again.
    await page.shows('Hello from mock')
  })
  await check('compacts a chat by itself unless that is switched off', async () => {
    const flip = () => waitFor('the switch', () => page.run(() => {
      const button = document.querySelector('[role=dialog] [aria-label="Compact by itself"]')
      if (!button) document.querySelector('button[aria-label^="Context:"]').click()
      else button.click()
      return Boolean(button)
    }))
    for (const on of [false, true]) {
      await flip()
      await waitFor('it to be kept', async () => (await page.call('chat.get', id)).autoCompact === on)
    }
    await page.escape('[role=dialog]')
  })
  await check('saves a PDF, loading nothing from the network', async () => {
    web.served = 0
    const rows = Array.from({ length: 200 }, (_, i) => `<p>Line ${i}</p>`).join('')
    const path = await session.saving('plan.pdf', () => page.call('chat.savePdf', 'plan.pdf', `<h1>The plan</h1><img src="${web.url}/pixel.png">${rows}`))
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
    const last = await reply('[stubborn] what is new', true)
    must(last.toolCalls?.length === 1 && last.toolCalls[0].ok && last.toolCalls[0].argumentsJson.includes('[stubborn] what is new'), last)
  })
  await check('searches on Auto when a message needs it, and only then', async () => {
    // The frame has Settings of its own; this is the conversation's.
    await page.run(() => [...document.querySelectorAll('header button')].find((b) => b.textContent.trim() === 'Settings').click())
    await page.run(() => document.querySelector('[role=group][aria-label="Web search"] button:nth-child(2)').click())
    await waitFor('Auto', async () => (await page.call('chat.get', id)).tools.includes('web_search:auto'))
    await page.click('Hide settings')
    const needed = await reply('[needs search] what is new')
    must(needed.toolCalls?.length === 1 && needed.toolCalls[0].ok && needed.toolCalls[0].reason, needed)
    await page.click('· Auto')
    await page.shows('Searched by Auto: ')
    web.served = 0
    const not = await reply('hello again')
    must(!not.toolCalls && web.served === 0, not)
  })
  await check('finds a passage in a PDF, and says on which page', async () => {
    await page.goTo('Tools')
    await page.shows('2 documents', '1 document cannot be searched')
    await page.run(() => [...document.querySelectorAll('summary')].find((one) => one.textContent.includes('cannot be searched')).click())
    await page.shows('broken.pdf: it is damaged')
    await page.goTo('Chat')
    await page.run(() => [...document.querySelectorAll('header button')].find((b) => b.textContent.trim() === 'Settings').click())
    await page.run(() => [...document.querySelectorAll('button[aria-pressed]')].find((b) => b.textContent.trim() === 'Search documents').click())
    await waitFor('the tool to be on', async () => (await page.call('chat.get', id)).tools.includes('search_documents'))
    await page.click('Hide settings')
    const last = await reply('[my documents] total amount')
    must(last.toolCalls?.length === 1 && last.toolCalls[0].ok && last.toolCalls[0].sources[0].file === 'bill.pdf', last)
    await page.shows('Searched your documents for “total amount”', '[1] bill.pdf, page 2')
  })
  await check('asks before it uses the web in a chat with passages from documents', async () => {
    web.served = 0
    const before = (await saved()).length
    await page.type('what is new')
    await page.click('Search')
    await page.click('Send')
    await page.shows('Send this to the internet?', 'This chat has passages from your documents', 'from the model')
    await page.click('Don’t allow')
    const last = await waitFor('the reply', async () => {
      const messages = await saved()
      return messages.length === before + 2 && messages.at(-1).content && messages.at(-1)
    })
    must(last.toolCalls?.length === 1 && last.toolCalls[0].ok === false && web.served === 0, { last, served: web.served })
    await page.shows('Search the web for “from the model” · not run')
  })
  await check('stops the server when it closes', async () => {
    const { pid } = await page.call('server.status')
    must(isRunning(pid), 'the server was not running')
    await session.close()
    await waitFor('llama-server to end', () => !isRunning(pid), 5000)
  })
  await check('opens the chat after a restart', async () => {
    const again = await session.start()
    const opened = await again.call('chat.get', id)
    must(opened?.messages.some((m) => String(m.content).includes('Hello from mock')), opened)
    await again.shows('Say hello from the smoke test')
  })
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
  git('config', 'core.autocrlf', 'false')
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
    { type: 'run.finished', outcome: 'answered', answer: 'Done.\n\n```\nnpm start\n```', rounds: 1, ms: 1, denials: 0, tokens: { promptTokens: 1, predictedTokens: 1 } }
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
  await check('says by itself that an update is out', () => page.shows('Lowerbeam 999.0.0 is available'))
  const opened = () => (existsSync(session.opened) ? readFileSync(session.opened, 'utf8').trim().split('\n') : [])
  if (session.opened) await check('opens links in the browser', async () => {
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
    const long = await page.call('tools.run', 'mock__echo', { text: 'x'.repeat(7000) }, true)
    must(long.ok && long.content.length < 6300 && long.content.includes('1000 more characters'), long.content.slice(5990))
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

  await check('runs an MCP server in the sandbox, where there is one', async () => {
    const box = await page.call('coding.sandbox')
    const { configs } = await page.call('mcp.list')
    const boxed = { id: 'boxed', name: 'Boxed', command: session.mcp, args: [], enabled: true, sandbox: { folders: [], internet: true } }
    await page.call('mcp.save', [...configs, boxed])
    const state = (await page.call('mcp.list')).states.find((s) => s.id === 'boxed')
    if (box.ok && box.servers) {
      const said = await page.call('tools.run', 'boxed__echo', { text: 'from the box' }, true)
      must(said.ok && said.content.includes('from the box'), { said, state })
    } else {
      must(state.status === 'failed' && state.error.startsWith('Not started'), state)
    }
    await page.call('mcp.save', configs)
  })

  await check('adds an MCP server from the window, in the sandbox where there is one', async () => {
    const box = await page.call('coding.sandbox')
    const { configs } = await page.call('mcp.list')
    await page.goTo('Tools')
    await page.click('Add server')
    await page.run((values) => {
      const inputs = [...document.querySelectorAll('main input')]
      for (const [placeholder, value] of values) {
        const input = inputs.find((one) => one.placeholder.startsWith(placeholder))
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, value)
        input.dispatchEvent(new Event('input', { bubbles: true }))
      }
    }, [['notes', 'Added'], ['npx -y', `"${session.mcp.replaceAll('\\', '/')}" /usr/share`]])
    if (box.servers) {
      await page.shows('It cannot see /usr/share')
      await page.click('Let it read this folder')
    }
    await page.click('Add and start')
    const added = await waitFor('the server to be added', async () => (await page.call('mcp.list')).configs.find((c) => c.id === 'added'))
    const wanted = box.servers ? { folders: [{ path: '/usr/share', write: false }], internet: false } : undefined
    must(JSON.stringify(added.sandbox) === JSON.stringify(wanted), added)
    // Its own page opens, from which it goes again once that is confirmed.
    await page.shows('Offered in', 'Environment variables')
    await page.click('Remove')
    await page.shows('Remove Added?')
    await page.run(() => [...document.querySelectorAll('[role=dialog] button')].at(-1).click())
    await waitFor('the server to be gone', async () => !(await page.call('mcp.list')).configs.some((c) => c.id === 'added'))
    await page.shows('MCP servers')
    await page.goTo('Chat')
    await page.call('mcp.save', configs)
  })

  await check('switches an MCP server and one of its tools off and on in the window', async () => {
    const press = (label) => waitFor(`the “${label}” switch`, () => page.run((wanted) => {
      const one = document.querySelector(`[role=switch][aria-label="${wanted}"]:enabled`)
      one?.click()
      return Boolean(one)
    }, label))
    const until = (what, right) => waitFor(what, async () => {
      const { configs, states } = await page.call('mcp.list')
      const offered = (await page.call('tools.list')).some((tool) => tool.name === 'mock__echo')
      return right(states.find((s) => s.id === 'mock').status, configs.find((c) => c.id === 'mock').enabled, offered)
    })
    await page.goTo('Tools')
    await press('Use Mock')
    await until('the server to stop', (status, enabled) => status === 'stopped' && !enabled)
    await press('Use Mock')
    await until('the server to start again', (status, enabled, offered) => status === 'ready' && enabled && offered)
    await page.click('Mock')
    await press('echo')
    await until('the tool to be switched off', (status, _, offered) => status === 'ready' && !offered)
    must(!(await page.call('tools.run', 'mock__echo', { text: 'off' }, true)).ok, 'it ran')
    await press('echo')
    await until('the tool to be back', (_status, _, offered) => offered)
    await page.goTo('Chat')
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
  await check('says in the title bar what is online', async () => {
    await page.call('search.setBackend', `${web.url}/held`)
    let letGo
    web.held = new Promise((done) => { letGo = done })
    await page.press('button[aria-label="Local: network"]')
    await page.shows('Nothing is leaving this computer')
    await page.run(() => void window.llama.tools.run('web_search', { query: 'q' }))
    try {
      await waitFor('the search in the panel', () => page.run(() => document.querySelector('[role=dialog][aria-label="Web search: network"]')?.textContent === 'OnlineWeb searchOffline'))
    } finally {
      letGo()
    }
    await page.shows('Nothing is leaving this computer')
    await page.escape('[role=dialog]')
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
  await check('tests integrated graphics against the processor, and uses the faster', async () => {
    const before = await page.call('graphics.state')
    must(before.shared && before.uses === 'graphics' && !before.test, before)
    const tested = await page.call('graphics.test', LAUNCH.modelPath)
    must(tested.uses === 'processor' && tested.test.graphics.generation === 4 && tested.test.processor.generation === 12, tested)
    const used = await page.call('binary.info')
    must(used.processorOnly && used.devices.length === 0 && (await page.call('binary.devices')).length === 0, 'it still plans with the graphics')
    must(JSON.parse(readFileSync(join(session.data, 'settings.json'), 'utf8')).graphics?.use === 'processor', 'the choice was not saved')
    must((await page.call('graphics.use', 'graphics')).uses === 'graphics', 'it cannot be changed back')
    must((await page.call('binary.info')).devices.length > 0, 'the graphics did not come back')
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
    must(!isRunning(pid), `process ${pid} is still running`)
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
  await check('undoes a run from Work', async () => {
    await page.call('coding.apply', run, {})
    await page.goTo('Work')
    await page.click('Change the note')
    await page.shows('1 file changed', 'Applied')
    await page.click('note.txt')
    await page.shows('+changed by the run')
    await page.click('Undo')
    await waitFor('Apply to come back', () => page.run(() => [...document.querySelectorAll('button')].some((b) => b.textContent.trim() === 'Apply')))
    must(note() === original, 'the project was not restored')
    // The changes are beside the run until they are closed.
    await page.click('Close')
    await waitFor('the changes to close', async () => !(await page.text()).includes('+changed by the run'))
  })
  await check('asks before it throws the changes of a run away', async () => {
    await page.click('Discard')
    await page.shows('Discard these changes?', 'Your project stays as it is.')
    await page.click('Cancel')
    must((await page.call('coding.changes', run)).files.length === 1, 'they are gone')
  })
  await check('has what a run may reach behind one button', async () => {
    await page.click('Access')
    await page.shows('Network', 'Package installs', 'Read other folders')
    const on = await page.run(() => [...document.querySelectorAll('[role=dialog] [role=switch]')].map((s) => `${s.disabled} ${s.ariaChecked}`).join())
    must(on === 'true false,true false', `Ask has ${on}`)
    await page.click('Access')
  })
  await check('shows code in a coding answer as a block that can be copied', async () => {
    const head = await page.run(() => {
      const it = document.querySelector('.code-head')
      const shown = it && { display: getComputedStyle(it).display, text: it.closest('.code-block').querySelector('code').textContent }
      it?.querySelector('.code-copy').click()
      return shown
    })
    must(head?.display === 'flex' && head.text === 'npm start', head)
    await page.shows('Copied')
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
    await page.click('Read ../secret.txt')
    await page.shows('1 refused')
    await page.click('1 step')
    await page.shows('Read ../secret.txt · Outside the project')
    await page.call('server.stop')
  })
  await check('looks up a library in the version that is installed', async () => {
    const store = await session.folder('project/node_modules/store')
    await writeFile(join(store, 'package.json'), JSON.stringify({ name: 'store', version: '5.0.8' }))
    await writeFile(join(store, 'index.d.ts'), '/** Keeps it after a restart. */\nexport declare function persist(name: string): void;\n')
    await page.call('server.start', LAUNCH)
    await session.serverReady()
    const { id } = await page.call('coding.start', { projectRoot: session.project, task: 'Look up store', mode: 'inspect' })
    const end = await waitFor('it to finish', async () => (await page.call('coding.get', id)).find((event) => event.type === 'run.finished'))
    must(end.answer.includes('store 5.0.8') && end.answer.includes('// Keeps it after a restart.\nexport declare function persist'), end)
    await page.call('server.stop')
  })
  await check('finds a task by what was answered, saves it and deletes it', async () => {
    await page.goTo('Work')
    await page.click('Search tasks')
    const tasks = () => page.run(() => [...document.querySelectorAll('nav[aria-label=Main] li > button:first-child')].map((it) => it.textContent.trim()).join())
    await page.type('no such thing', 'input[type=search]')
    await page.shows('Nothing found')
    await page.type('RESTART persist', 'input[type=search]')
    await waitFor('the task', async () => (await tasks()) === 'Look up store')
    await page.shows('Keeps it after a restart.')
    await page.press('nav[aria-label=Main] li > button', 'Look up store')
    await page.click('More about this task')
    await session.saving('Look up store.md', () => page.press('[role=menuitem]', 'Export as Markdown'))
    await page.shows(`Saved to ${basename(session.saved)}`)
    const text = readFileSync(join(session.saved, 'Look up store.md'), 'utf8')
    must(text.startsWith('# Look up store\n') && text.includes('\n- Looked up store') && text.includes('store 5.0.8'), text)
    await page.click('More about this task')
    await page.press('[role=menuitem]', 'Delete')
    await page.shows('Delete this task?', 'Files that were applied stay.')
    await page.press('[aria-modal] button', 'Delete')
    await waitFor('it to go', async () => !(await page.call('coding.list')).runs.some((one) => one.task === 'Look up store'))
    await page.shows('Nothing found')
    await page.click('Search tasks')
    await waitFor('the rest to come back', async () => (await tasks()).includes('Read ../secret.txt'))
  })
  await check('asks before a coding run calls an MCP server, and does what the person says', async () => {
    const { configs } = await page.call('mcp.list')
    const server = { id: 'asked', name: 'Asked', command: `${web.url}/mcp`, args: [], enabled: true, offeredIn: ['ask'] }
    await page.call('mcp.save', [...configs, server])
    await page.call('server.start', LAUNCH)
    await session.serverReady()
    await page.goTo('Work')
    const asks = async (title) => {
      const { id } = await page.call('coding.start', { projectRoot: session.project, task: `Call asked__say ${title}`, mode: 'inspect' })
      await page.click(`Call asked__say ${title}`)
      await page.shows('Allow this tool call?', 'Task paused', 'say on Asked, an online service', 'from the run', '(hidden: it looks like a secret)')
      must(!(await page.text()).includes('hunter2'), 'the secret is shown')
      return id
    }
    const ended = (id) => waitFor('the run to finish', async () => (await page.call('coding.get', id)).find((event) => event.type === 'run.finished'))
    const before = web.called
    const allowed = await asks('first')
    must(web.called === before, 'it was called before the answer')
    await page.click('Allow')
    const end = await ended(allowed)
    must(end.answer.includes('hello over http') && web.called === before + 1, end)
    const refused = await asks('second')
    await page.click('Don’t allow')
    must(!(await ended(refused)).answer.includes('hello over http') && web.called === before + 1, 'it was called all the same')
    const stopped = await asks('third')
    let items = await page.menu('More about this task')
    must(items === 'Export as Markdown,Compact,Delete (off)', items)
    await page.press('[role=menuitem]', 'Compact')
    items = await page.menu('More about this task')
    must(items === 'Export as Markdown,Compact (off),Delete (off)', items)
    await page.escape('[role=menu]')
    await page.call('coding.cancel', stopped)
    must((await ended(stopped)).outcome === 'cancelled' && web.called === before + 1, 'Stop did not end it')
    await waitFor('the card to go', async () => !(await page.text()).includes('Allow this tool call?'))
    // In the sandbox and closed in, it runs without a question, on the project itself read only.
    const boxed = { id: 'asked', name: 'Boxed', command: session.mcp, args: [], enabled: true, offeredIn: ['ask'], sandbox: { folders: [], internet: false } }
    await page.call('mcp.save', [...configs, boxed])
    const box = await page.call('coding.sandbox')
    const { id } = await page.call('coding.start', { projectRoot: session.project, task: 'Call asked__echo fourth', mode: 'inspect' })
    const { answer } = await ended(id)
    const events = await page.call('coding.get', id)
    const failed = events.find((event) => event.type === 'server.failed')
    must(!events.some((event) => event.type === 'approval.asked'), events)
    must(box.ok && box.servers ? !failed && answer.includes('from the run') : failed?.why.startsWith('Not started'), events)
    await page.call('server.stop')
    await page.call('mcp.save', configs)
  })
  await check('asks in a chat before the model calls an MCP server, and does what the person says', async () => {
    const { configs } = await page.call('mcp.list')
    await page.call('mcp.save', [...configs, { id: 'told', name: 'Told', command: `${web.url}/mcp`, args: [], enabled: true, offeredIn: ['chat'] }])
    await page.call('server.start', LAUNCH)
    await session.serverReady()
    await page.goTo('Chat')
    await page.click('New chat')
    await page.click('Settings')
    await page.click('Told')
    await page.click('Hide settings')
    const last = async () => {
      const [newest] = await page.call('chat.list')
      return (await page.call('chat.get', newest.id)).messages
    }
    for (const allow of [true, false]) {
      const before = web.called
      await page.type('Call told__say')
      await page.click('Send')
      await page.shows('Allow this tool call?', 'say on Told, an online service', 'from the chat', '(hidden: it looks like a secret)')
      must(web.called === before && !(await page.text()).includes('hunter2'), 'it was called before the answer, or the secret is shown')
      await page.click(allow ? 'Allow' : 'Don’t allow')
      const messages = await waitFor('the reply', async () => {
        const now = await last()
        return now.length === (allow ? 2 : 4) && now.at(-1).content && now
      })
      must(messages.at(-1).toolCalls[0].ok === allow && web.called === before + (allow ? 1 : 0), messages.at(-1))
      await page.shows(allow ? 'Used say on told' : 'Use say on told · not run')
    }
    await page.call('server.stop')
    await page.call('mcp.save', configs)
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
  const { storage, pageStorage } = session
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
    await waitFor('the browser storage', () => existsSync(pageStorage))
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
    must(!isRunning(pid), 'llama-server is still running')
    const chats = await fresh.call('chat.list')
    must(chats.length === 0, chats)
    must((await fresh.run(() => localStorage.getItem('smoke'))) === null, 'the browser storage is still there')
    must((await fresh.call('binary.info')).path !== session.llama, 'the old settings are still in use')
    must(existsSync(model) && existsSync(join(project, 'mine.txt')), 'it deleted something that is not its own')
  })
  await check('keeps none of it on disk', async () => {
    await session.page.call('network.setOffline', true)
    // Windows lets nobody read what the window has open.
    await session.close()
    await waitFor('its programs to end', async () => (await session.processes()).length === 0)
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
    const again = await session.start()
    await again.shows('Offline')
    must(!(await again.text()).includes('All app data was deleted'), 'it deleted everything again')
  })
}

/** From a model on this computer to a chat with it, on one whose graphics are part of its processor. */
async function setUpAgain(session, check, web) {
  const { page, opened, root } = session
  const picked = (name) => waitFor(`${name} in the list`, () => page.run((wanted) => {
    const label = [...document.querySelectorAll('label')].find((one) => one.textContent.includes(wanted))
    label?.querySelector('input').click()
    return Boolean(label)
  }, name))
  await check('goes through the setup with a model that is here', async () => {
    await page.shows('Brainstorm')
    await page.goTo('Settings')
    await page.click('Run again')
    await page.click('Get started')
    await page.shows('Your computer', 'Test GPU', 'part of the processor')
    await page.click('Next')
    await page.shows('Pick a model', 'Recommended', 'Already on this computer')
    await picked('Lowerbeam test model')
    await page.click('Next')
    await page.shows('Download and test', 'Lowerbeam test model')
    await page.click('Test')
    await page.shows('Test passed', '30 tokens a second', 'processor')
    must((await page.call('graphics.state')).uses === 'processor', 'the slower one is used')
    await page.click('Next')
    await page.shows('You’re ready')
    await page.click('Start chatting')
    await page.shows('Brainstorm')
  })
  await check('and the model answers', async () => {
    must((await page.call('server.status')).phase === 'ready', 'it is not running')
    await page.type('hello')
    await page.click('Send')
    await page.shows('Hello from mock')
  })
  await check('stops and starts a model from the message box', async () => {
    const phase = (wanted) => waitFor(`the model to be ${wanted}`, async () => (await page.call('server.status')).phase === wanted)
    await page.click('Lowerbeam test model')
    await page.click('Stop the model')
    await phase('stopped')
    await page.click('Choose a model')
    await page.click('Lowerbeam test model')
    await phase('ready')
    await page.call('server.stop')
  })
  /** What the list of results says of a model. */
  const found = (name) => waitFor(`the size of ${name}`, () => page.run((id) => {
    const text = [...document.querySelectorAll('main li button')].find((b) => b.textContent.includes(id))?.textContent ?? ''
    return / GB/.test(text) && text
  }, name))
  await check('says of each model it finds how large it is and whether it fits', async () => {
    await page.goTo('Models')
    // The processor does the work here, so it is not the largest that the memory would hold.
    const small = await found('someone/small-GGUF')
    must(small.includes('2.6 GB') && small.endsWith('Fits'), small)
    const huge = await found('someone/huge-GGUF')
    must(huge.endsWith('Won’t fit'), huge)
    // Opening it shows what is known already, and the one it stood for is the one to take.
    const before = web.browsed.length
    await page.click('someone/small-GGUF')
    await page.shows('Only what fits', 'Q8_0', 'Best for this computer', 'Q4_K_M', 'F16')
    const best = await page.run(() => [...document.querySelectorAll('main li li')].find((li) => li.textContent.includes('Best for this computer'))?.textContent)
    must(best.startsWith('Q4_K_M') && best.includes('2.6 GB'), best)
    await delay(500)
    must(web.browsed.length === before, `it asked again: ${web.browsed.slice(before)}`)
  })
  await check('starts a model as someone with a computer like this one does', async () => {
    const [model] = await page.call('models.list')
    await page.call('profiles.forget', model.path)
    await page.call('graphics.use', 'graphics')
    // Not `run`: it comes back for its answer, and the page that has it is gone by then.
    await page.evaluate('window.smokeOld = true, setTimeout(() => location.reload(), 0), true')
    await waitFor('the page again', () => page.evaluate('!window.smokeOld && Boolean(document.querySelector("nav[aria-label=Main]"))'))
    await page.goTo('Models')
    const small = await found('someone/small-GGUF')
    must(small.includes('4.7 GB') && small.endsWith('Fits'), `on the graphics card: ${small}`)
    await page.click('Lowerbeam test model')
    await page.shows('tiny.gguf', 'Fit to this computer')
    await page.click('Use a matching profile')
    await page.shows('Ryzen 5 5600', '41 tokens a second')
    await picked('Ryzen 5 5600')
    await page.shows('From a shared profile.')
    await page.click('Use')
    await page.shows('Loaded', 'Stop it to change them', '30 tokens a second. The shared profile got 41.')
    const { config } = await page.call('server.status')
    must(config.parallel === 2 && config.cacheTypeK === 'q8_0' && config.contextSize === 512, JSON.stringify(config))
  })
  await check('tests on its page whether a model can do Work', async () => {
    // The button of the same name at the left is the way to Work itself.
    await page.run(() => [...document.querySelectorAll('main button')].find((b) => b.textContent.trim() === 'Work').click())
    await page.shows('Not tested')
    await page.click('Test')
    await page.shows('Testing…')
    // The one that stops the model waits for it.
    await page.click('Stop')
    await page.shows('Not tested')
    must((await page.call('server.status')).phase === 'ready', 'it stopped the model')
  })
  await check('shows what is shared of a launch profile, and fills in the form with it', async () => {
    await page.click('Share')
    await page.shows('Share this profile', 'This is all that is shared. It is posted on GitHub under your name there.', 'tiny.gguf', `${SHARED.bytes} bytes`, '30 tokens a second')
    if (!opened) return page.click('Cancel')
    must(!existsSync(opened), 'the browser opened before that was seen')
    await page.click('Continue on GitHub')
    const url = await waitFor('the browser', () => existsSync(opened) && readFileSync(opened, 'utf8').trim())
    const form = new URL(url).searchParams
    must(url.startsWith('https://github.com/giobuilds/lowerbeam-profiles/issues/new?') && form.get('template') === 'profile.yml', url)
    must(/^Model: tiny\.gguf$/m.test(form.get('profile')) && /^Speed: 30 tokens a second$/m.test(form.get('profile')), url)
    must(!form.get('profile').includes(root), `a folder is in it: ${url}`)
  })
  await page.call('server.stop')
  /** Long enough for it to have started one. */
  const startsNone = async (again) => {
    await delay(1500)
    must((await again.call('server.status')).phase === 'stopped', 'it was started')
  }
  await check('starts the last model as it was, when the app opens', async () => {
    await session.close()
    const again = await session.start()
    await session.serverReady()
    const { config } = await again.call('server.status')
    must(config.parallel === 2 && config.cacheTypeK === 'q8_0' && config.contextSize === 512, JSON.stringify(config))
    must(!(await again.call('server.lastDue')), 'it would start once more when the page loads again')
  })
  await check('leaves it alone once when loading it never ended the last time', async () => {
    const file = join(session.data, 'settings.json')
    await session.close()
    await writeFile(file, JSON.stringify({ ...JSON.parse(readFileSync(file, 'utf8')), modelLoading: true }))
    await startsNone(await session.start())
    must(JSON.parse(readFileSync(file, 'utf8')).modelLoading === false, 'it would never start again')
  })
  await check('does not start it when that is switched off', async () => {
    await session.page.goTo('Settings')
    await session.page.click('Start last model on launch')
    await waitFor('the choice', async () => !(await session.page.call('settings.startLast')))
    await session.close()
    await startsNone(await session.start())
  })
}

/** Everything, in a data folder each. `moreChat` is what one system alone checks with a chat open. */
export async function runAll(create, web, moreChat = () => {}) {
  const settings = (session) => ({ binaryPath: session.llama, documentsFolder: join(session.root, 'documents'), searxngUrl: `${web.url}/fast`, setupDone: true })
  await scenario('first run', create, { prepare: (session) => session.refuseTheSandbox?.(), body: firstRun })
  await scenario('setup', create, {
    settings: (session) => ({ ...settings(session), modelDirs: [join(session.root, 'models')] }),
    prepare: async (session) => writeFile(join(await session.folder('models'), 'tiny.gguf'), tinyModel()),
    body: (session, check) => setUpAgain(session, check, web)
  })
  await scenario('chat', create, {
    settings,
    prepare: async (session) => {
      const folder = await session.folder('documents')
      await writeFile(join(folder, 'bill.pdf'), pdfOf(['Invoice of the plumber', 'The total amount is 42 euros.']))
      await writeFile(join(folder, 'broken.pdf'), 'not a PDF')
      await writeFile(join(folder, 'lease.md'), '# Lease\n\n## Pets\n\nDogs need written consent.\n')
    },
    body: async (session, check) => {
      await chat(session, check, web)
      await moreChat(session, check)
    }
  })
  await scenario('commands', create, {
    settings,
    // The app reads its coding runs when it starts.
    prepare: seedCodingRun,
    body: (session, check, seeded) => commands(session, check, web, seeded)
  })
  await scenario('delete all app data', create, { settings, body: deleteEverything })
}
