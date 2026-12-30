#!/usr/bin/env node
/**
 * Installs the built Windows app, uses it, and removes it again.
 *
 *   node scripts/smoke-windows.mjs [--artifacts dir] [path to the installer]
 *   node scripts/smoke-windows.mjs --store [--artifacts dir]
 *
 * With --store it is the Microsoft Store package that scripts/msix.mjs made,
 * and the llama.cpp in it is used too. CI signs a copy with a certificate it
 * makes and trusts for the run, and installs that. Your computer is not asked
 * to trust one: there the package's folder is registered, which takes
 * Developer Mode (Windows Settings, For developers).
 *
 * What scripts/smoke.mjs does on Linux, for the parts only Windows has: the
 * installer, the window, the save window with a PDF, the sandbox a coding run's
 * commands are in, and the uninstaller, which must leave the person's data alone
 * unless it is told to delete it.
 *
 * The app goes to a temporary folder and keeps its data in another. Only the
 * last step uses the folder a person's data is in, and it is skipped where
 * there is one. The installer still writes its Start menu entry and its line in
 * Installed apps, and the uninstaller takes them out, so it refuses to run
 * where Lowerbeam is installed. The app's window opens on your desktop for a
 * few seconds.
 *
 * Run it from an ordinary terminal, not as an administrator: see POLICIES.
 */
import { execFileSync, spawn, spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { createServer as createSocket } from 'node:net'
import { homedir, tmpdir } from 'node:os'
import { basename, dirname, join, resolve } from 'node:path'
import { setTimeout as delay } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { layout, sdk } from './msix.mjs'
import { tinyModel } from './tiny-model.mjs'

const repo = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const args = process.argv.slice(2)
const flag = args.indexOf('--artifacts')
const artifacts = flag >= 0 ? resolve(args.splice(flag, 2)[1] ?? 'smoke-artifacts') : null
const store = args.includes('--store')
if (store) args.splice(args.indexOf('--store'), 1)
const { version } = JSON.parse(readFileSync(join(repo, 'package.json'), 'utf8'))
const bundles = join(repo, 'src-tauri/target/release/bundle')
const installer = args[0] ? resolve(args[0]) : store ? join(bundles, 'msix', `Lowerbeam_${version}_x64.msix`) : join(bundles, 'nsis', `Lowerbeam_${version}_x64-setup.exe`)

const INSTALLED = 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Lowerbeam'
/** Where it was installed, which an uninstall leaves for the next install to offer. */
const REMEMBERED = 'HKCU\\Software\\giobuilds\\Lowerbeam'

/** Answers the save window of process SMOKE_PID with the path SMOKE_PATH, without the keyboard. */
const ANSWER = `
Add-Type -TypeDefinition @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class SaveWindow {
  delegate bool Each(IntPtr window, IntPtr data);
  [DllImport("user32")] static extern bool EnumWindows(Each each, IntPtr data);
  [DllImport("user32")] static extern bool EnumChildWindows(IntPtr parent, Each each, IntPtr data);
  [DllImport("user32")] static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
  [DllImport("user32")] static extern int GetDlgCtrlID(IntPtr window);
  [DllImport("user32")] static extern IntPtr GetDlgItem(IntPtr window, int id);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int size);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr window, uint message, IntPtr w, string text);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr window, uint message, IntPtr w, StringBuilder text);
  [DllImport("user32")] static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
  static string Class(IntPtr window) { var name = new StringBuilder(64); GetClassName(window, name, 64); return name.ToString(); }
  public static bool Answer(uint app, string path) {
    IntPtr dialog = IntPtr.Zero, name = IntPtr.Zero;
    EnumWindows((window, _) => {
      uint process; GetWindowThreadProcessId(window, out process);
      if (process == app && IsWindowVisible(window) && Class(window) == "#32770") dialog = window;
      return dialog == IntPtr.Zero;
    }, IntPtr.Zero);
    if (dialog == IntPtr.Zero) return false;
    // The box for the file's name, and the Save button.
    EnumChildWindows(dialog, (window, _) => {
      if (Class(window) == "Edit" && GetDlgCtrlID(window) == 1001) name = window;
      return name == IntPtr.Zero;
    }, IntPtr.Zero);
    IntPtr save = GetDlgItem(dialog, 1);
    if (name == IntPtr.Zero || save == IntPtr.Zero) return false;
    // Replaced as typing does it: set all at once, the window would not notice. It
    // writes the name it suggests a moment after it opens, so look that ours stays.
    PostMessage(name, 0x00B1, IntPtr.Zero, (IntPtr)(-1));
    System.Threading.Thread.Sleep(100);
    SendMessage(name, 0x00C2, (IntPtr)1, path);
    System.Threading.Thread.Sleep(500);
    var now = new StringBuilder(1024); SendMessage(name, 0x000D, (IntPtr)1024, now);
    return now.ToString() == path && PostMessage(save, 0x00F5, IntPtr.Zero, IntPtr.Zero);
  }
}
'@
$until = (Get-Date).AddSeconds(20)
while ((Get-Date) -lt $until) {
  if ([SaveWindow]::Answer([uint32]$env:SMOKE_PID, $env:SMOKE_PATH)) { exit 0 }
  Start-Sleep -Milliseconds 200
}
exit 1
`

/**
 * What there is to know when the page cannot be reached: the programs this
 * test started, with the arguments they got, and whether they run as an
 * administrator. On CI, where the desktop is nobody's, a picture of it too.
 */
const LOOK = `
$me = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
"administrator: $($me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator))"
Get-CimInstance Win32_Process | Where-Object { $_.ProcessId -ne $PID -and "$($_.CommandLine)" -match "$([regex]::Escape($env:SMOKE_NAME))|--webview-exe-name=lowerbeam\\.exe" } | ForEach-Object {
  $title = (Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue).MainWindowTitle
  ""
  "$($_.Name) $($_.ProcessId), started by $($_.ParentProcessId), window '$title'"
  $_.CommandLine
}
if ($env:CI) {
  Add-Type -AssemblyName System.Windows.Forms, System.Drawing
  $screen = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $picture = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
  [System.Drawing.Graphics]::FromImage($picture).CopyFromScreen($screen.Location, [System.Drawing.Point]::Empty, $screen.Size)
  $picture.Save($env:SMOKE_PICTURE)
}
`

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
      last = err
    }
    await delay(100)
  }
  throw new Error(`${what}: nothing after ${timeoutMs / 1000} s${last ? ` (${last.message})` : ''}`)
}

function freePort() {
  return new Promise((done) => {
    const socket = createSocket().listen(0, '127.0.0.1', () => {
      const { port } = socket.address()
      socket.close(() => done(port))
    })
  })
}

const inRegistry = (key) => {
  try {
    execFileSync('reg', ['query', key], { stdio: 'ignore' })
    return true
  } catch {
    return false
  }
}

const powershell = (script, env = {}) =>
  execFileSync('powershell', ['-NoProfile', '-Command', `$ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'; ${script}`], {
    encoding: 'utf8',
    env: { ...process.env, ...env },
    stdio: ['ignore', 'pipe', 'pipe']
  }).trim()

/** The Store package's name and publisher. */
const [, packageName, publisher] = /<Identity Name="([^"]+)" Publisher="([^"]+)"/.exec(readFileSync(join(repo, 'src-tauri/windows/store/AppxManifest.xml'), 'utf8'))
const packageFolder = () => powershell(`(Get-AppxPackage -Name '${packageName}').InstallLocation`)
const isInstalled = () => (store ? packageFolder() !== '' : inRegistry(INSTALLED))

/** Makes a certificate for SMOKE_PUBLISHER, has the computer trust it, and says which it is. */
const TRUST = `
$cert = New-SelfSignedCertificate -Type Custom -Subject $env:SMOKE_PUBLISHER -KeyUsage DigitalSignature -CertStoreLocation Cert:\\CurrentUser\\My -TextExtension '2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}'
Export-Certificate -Cert $cert -FilePath $env:SMOKE_CERTIFICATE | Out-Null
Import-Certificate -FilePath $env:SMOKE_CERTIFICATE -CertStoreLocation Cert:\\LocalMachine\\TrustedPeople | Out-Null
$cert.Thumbprint`

function installPackage() {
  if (!process.env.CI) {
    powershell(`Add-AppxPackage -Register '${join(layout, 'AppxManifest.xml')}'`)
    return
  }
  const signed = join(root, 'Lowerbeam.msix')
  copyFileSync(installer, signed)
  const thumbprint = powershell(TRUST, { SMOKE_PUBLISHER: publisher, SMOKE_CERTIFICATE: join(root, 'test.cer') })
  execFileSync(sdk('signtool.exe'), ['sign', '/fd', 'SHA256', '/sha1', thumbprint, signed], { stdio: 'ignore' })
  powershell(`Add-AppxPackage -Path '${signed}'`)
}
const removePackage = () => powershell(`Get-AppxPackage -Name '${packageName}' | Remove-AppxPackage`)

/**
 * WebView2 ignores WEBVIEW2_* in a program that runs as an administrator, as
 * everything on a CI runner does, and takes only what is set for the whole
 * computer. So it is set there on CI, and nowhere else: left behind, it would
 * keep a debugging port open in the Lowerbeam someone uses.
 * https://learn.microsoft.com/microsoft-edge/webview2/concepts/security
 */
const POLICIES = 'HKLM\\SOFTWARE\\Policies\\Microsoft\\Edge\\WebView2'
// By its full name: Git Bash has a whoami of its own. These are the high and system integrity levels.
const whoami = join(process.env.SystemRoot ?? 'C:\\Windows', 'System32', 'whoami.exe')
const elevated = /S-1-16-(12288|16384)/.test(execFileSync(whoami, ['/groups'], { encoding: 'utf8' }))
const policies = []
function setPolicy(name, value) {
  execFileSync('reg', ['add', `${POLICIES}\\${name}`, '/v', 'lowerbeam.exe', '/t', 'REG_SZ', '/d', value, '/f'], { stdio: 'ignore' })
  policies.push(name)
}

/** Run an installer or uninstaller. NSIS wants /D= last and unquoted, spaces and all. */
const run = (program, line) =>
  new Promise((done, fail) => {
    const child = spawn(program, [line], { windowsVerbatimArguments: true, argv0: `"${program}"`, stdio: 'ignore' })
    child.once('error', fail)
    child.once('exit', (code) => (code === 0 ? done() : fail(new Error(`${program} ended with ${code}`))))
  })

/** The page, through WebView2's debugging port. */
async function openPage(port, app) {
  const target = await waitFor('the window', async () => {
    must(app.exitCode === null, `the app ended with ${app.exitCode}`)
    const pages = await fetch(`http://127.0.0.1:${port}/json`).then((res) => res.json())
    return pages.find((page) => page.type === 'page' && page.url.includes('tauri.localhost'))
  }, 60000)
  const socket = new WebSocket(target.webSocketDebuggerUrl)
  await new Promise((done, fail) => {
    socket.onopen = done
    socket.onerror = () => fail(new Error('the debugging port refused'))
  })
  let id = 0
  const waiting = new Map()
  const errors = []
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data)
    if (message.method === 'Runtime.exceptionThrown') errors.push(message.params.exceptionDetails.exception?.description ?? 'an error')
    waiting.get(message.id)?.(message)
    waiting.delete(message.id)
  }
  const send = (method, params = {}) =>
    new Promise((done) => {
      waiting.set(++id, done)
      socket.send(JSON.stringify({ id, method, params }))
    })
  await send('Runtime.enable')
  const evaluate = async (expression) => {
    const { result } = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true })
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? 'the page threw')
    return result.result.value
  }
  return {
    errors,
    evaluate,
    call: (method, ...params) => evaluate(`window.llama.${method}(...${JSON.stringify(params)})`),
    screenshot: async () => Buffer.from((await send('Page.captureScreenshot')).result.data, 'base64')
  }
}

must(existsSync(installer), `There is nothing at ${installer}. Build it with npm run tauri:${store ? 'store' : 'build'}.`)
must(!isInstalled(), 'Lowerbeam is installed here, and this would remove it.')
must(!elevated || process.env.CI, 'This is running as an administrator, where WebView2 cannot be tested. Run it from an ordinary terminal.')

// With a space, as most people's folders have.
// Spelled in full: TEMP can be the short C:\Users\RUNNER~1, which the save
// window does not answer with. An app from the Store gets a private copy of
// AppData, where TEMP is, so what it writes there would not be found.
const root = realpathSync.native(mkdtempSync(join(store ? join(repo, 'src-tauri/target') : tmpdir(), 'lowerbeam smoke-')))
/** Where the app is. Windows chooses for a package, and gives its program a name to start it by. */
let place = join(root, 'app')
const program = store ? join(process.env.LOCALAPPDATA, 'Microsoft/WindowsApps/lowerbeam.exe') : join(place, 'lowerbeam.exe')
const data = join(root, 'data')
const web = { served: 0 }
const remembered = inRegistry(REMEMBERED)
/** Where a person's data is, and their window's storage. Nothing here may touch what was there before. */
const ownData = join(homedir(), '.lowerbeam')
const inUse = (dir) => existsSync(dir) && readdirSync(dir).length > 0
const hasOwnData = inUse(ownData) || inUse(join(process.env.LOCALAPPDATA, 'dev.lowerbeam.tauri'))
let app
let page
let stderr = ''
let failed = false

async function check(what, fn) {
  if (failed) return
  try {
    await fn()
    console.log(`  ok   ${what}`)
  } catch (err) {
    failed = true
    console.log(` FAIL  ${what}\n       ${err.message}`)
    if (!artifacts) return
    mkdirSync(artifacts, { recursive: true })
    writeFileSync(join(artifacts, 'stderr.txt'), stderr)
    const picture = await Promise.race([page?.screenshot().catch(() => null), delay(5000)])
    if (picture) writeFileSync(join(artifacts, 'window.png'), picture)
    try {
      const programs = execFileSync('powershell', ['-NoProfile', '-Command', LOOK], {
        encoding: 'utf8',
        env: { ...process.env, SMOKE_NAME: basename(root), SMOKE_PICTURE: join(artifacts, 'desktop.png') },
        timeout: 30000
      })
      writeFileSync(join(artifacts, 'programs.txt'), programs)
      console.log(programs)
    } catch (err) {
      console.log(`       and its programs could not be listed: ${err.message}`)
    }
  }
}

await check('installs without asking for an administrator', async () => {
  if (store) {
    installPackage()
    place = packageFolder()
    must(existsSync(join(place, 'lowerbeam.exe')), readdirSync(place))
  } else {
    await run(installer, `/S /D=${place}`)
    must(existsSync(join(place, 'lowerbeam.exe')) && existsSync(join(place, 'uninstall.exe')), readdirSync(place))
  }
  must(readdirSync(join(place, 'measure', 'corpus')).length > 0, 'the files the app measures with are missing')
  must(isInstalled(), 'it is not in Installed apps')
})

await check('opens its window and answers', async () => {
  const port = await freePort()
  const profile = join(root, 'webview')
  const debugging = `--remote-debugging-port=${port}`
  if (elevated) {
    setPolicy('UserDataFolder', profile)
    setPolicy('AdditionalBrowserArguments', debugging)
  }
  app = spawn(program, [], {
    env: {
      ...process.env,
      LOWERBEAM_DATA_DIR: data,
      WEBVIEW2_USER_DATA_FOLDER: profile,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: debugging
    },
    stdio: ['ignore', 'ignore', 'pipe']
  })
  app.stderr.on('data', (chunk) => (stderr += chunk))
  page = await openPage(port, app)
  await waitFor('the tabs', () => page.evaluate("['Chat', 'Server', 'Coding'].every((tab) => document.body.innerText.includes(tab))"))
  const about = await page.call('app.about')
  must(about.version === version, about)
  await page.call('network.setOffline', true)
  must(readdirSync(data).includes('settings.json'), readdirSync(data))
})

if (store)
  await check('uses the llama.cpp that comes with it, and downloads none', async () => {
    const included = join(place, 'llama.cpp', 'llama.exe')
    const { tag } = JSON.parse(readFileSync(join(repo, 'src-tauri/windows/store/llama.json'), 'utf8'))
    const binary = await page.call('binary.info')
    must(binary.path === included && binary.version.includes(`build ${tag.slice(1)}`), `${binary.path} ${binary.version}`)
    must((await page.call('official.bundled')) === included, 'the page is told of another one')
    must((await page.call('update.state')).phase === 'store', 'it looks for new versions itself')
    const refused = await page.call('official.install', { backend: 'cpu', channel: 'pinned' }).then(() => 'nothing', (err) => err.message)
    must(refused.includes('comes with llama.cpp'), `a download was answered with ${refused}`)
    // Its folder has the version in its name, so it must not be written down.
    await page.call('binary.select', included)
    must(!JSON.parse(readFileSync(join(data, 'settings.json'), 'utf8')).binaryPath, 'its path was saved')

    await page.evaluate("[...document.querySelectorAll('button, a, [role=tab]')].find((el) => el.textContent.trim() === 'Server').click()")
    await waitFor('the Server panel', () => page.evaluate("document.body.innerText.includes('Included with Lowerbeam')"))
    must(!(await page.evaluate("document.body.innerText.includes('Download official build')")), 'the panel offers a download')

    const model = join(root, 'tiny.gguf')
    writeFileSync(model, tinyModel())
    await page.call('server.start', { modelPath: model, autoFit: false, gpuLayers: 0, contextSize: 512, flashAttn: false, noWarmup: false, cacheTypeK: 'f16', cacheTypeV: 'f16', parallel: 1, threads: -1, mmprojPath: null })
    const { port } = await waitFor('the model', async () => {
      const status = await page.call('server.status')
      must(status.phase !== 'crashed', status.error)
      return status.phase === 'ready' && status
    }, 60000)
    const body = JSON.stringify({ messages: [{ role: 'user', content: 'Hello' }], max_tokens: 8, ignore_eos: true })
    const { usage } = await fetch(`http://127.0.0.1:${port}/v1/chat/completions`, { method: 'POST', body }).then((res) => res.json())
    must(usage?.completion_tokens === 8, usage ?? 'no answer')
    await page.call('server.stop')
  })

// A Windows without the sandbox keeps Edit and run off, and says why.
const box = failed ? null : await page.call('coding.sandbox')
if (box && !box.ok) console.log(`  --   skipped the coding run: ${box.reason}`)
else
  await check('runs the commands of a coding run in the sandbox, and nothing leaves the copy', async () => {
    const llama = join(root, 'llama.cmd')
    writeFileSync(llama, `@"${process.execPath}" "${join(repo, 'src-tauri/tests/fixtures/fake-llama.mjs')}" %*\r\n`)
    const project = join(root, 'my project')
    mkdirSync(join(project, 'node_modules/said'), { recursive: true })
    writeFileSync(join(project, 'note.txt'), 'hello from the project\n')
    writeFileSync(join(project, 'node_modules/said/index.js'), "module.exports = 'from a package'\n")
    writeFileSync(join(project, 'use.cjs'), "console.log(require('said'))\n")
    const secret = join(root, 'secret.txt')
    writeFileSync(secret, 'kept from the model\n')
    const files = () => readdirSync(project, { recursive: true }).sort().join()
    const before = files()

    await page.call('binary.select', llama)
    await page.call('server.start', { modelPath: join(root, 'fake.gguf'), autoFit: false, gpuLayers: 0, contextSize: 8192, flashAttn: false, noWarmup: false, cacheTypeK: 'f16', cacheTypeV: 'f16', parallel: 1, threads: -1, mmprojPath: null })
    await waitFor('the stand-in for a model', async () => (await page.call('server.status')).phase === 'ready')
    const commands = [
      'cat note.txt && echo made > made.txt',
      `cat '${secret}'`,
      `echo out > '${join(root, 'out.txt')}'`,
      box.toolchain.startsWith('Node is lent') ? 'node use.cjs' : 'echo "from a package"'
    ]
    const task = ['Try this.', ...commands.map((command) => `Run ${command}`)].join('\n')
    const { id } = await page.call('coding.start', { projectRoot: project, task, mode: 'run' })
    const { outcome, answer } = await waitFor('the run', async () => (await page.call('coding.get', id)).find((event) => event.type === 'run.finished'), 60000)
    must(outcome === 'answered', outcome)
    must(answer.includes('hello from the project') && answer.includes('from a package'), answer)
    must(!answer.includes('kept from the model') && !existsSync(join(root, 'out.txt')), `it got out: ${answer}`)
    const { files: changed } = await page.call('coding.changes', id)
    must(changed.map((file) => file.path).join() === 'made.txt', changed)
    must(files() === before, `the project has ${files()}`)
    await page.call('coding.apply', id, {})
    must(existsSync(join(project, 'made.txt')), 'the change was not applied')

    await page.evaluate("[...document.querySelectorAll('button, a, [role=tab]')].find((el) => el.textContent.trim() === 'Coding').click()")
    await waitFor('Edit and run in the Coding tab', () => page.evaluate("[...document.querySelectorAll('option[value=run]')].some((el) => !el.disabled)"))
    await page.call('server.stop')
  })

await check('runs commands on the command line', async () => {
  const help = execFileSync(program, ['run', '--help'], { encoding: 'utf8' })
  must(help.startsWith('lowerbeam run --task'), help)
})

await check('saves a PDF, loading nothing from the network', async () => {
  const server = createServer((_, res) => {
    web.served++
    res.end()
  })
  await new Promise((done) => server.listen(0, '127.0.0.1', done))
  const target = join(root, 'the plan.pdf')
  // Text of more than 2 MB, the most the web engine takes in one piece.
  const rows = Array.from({ length: 200 }, (_, i) => `<p>Line ${i}</p>`).join('') + `<p hidden>${'x'.repeat(2 ** 21)}</p>`
  const body = `<h1>The plan ✓</h1><img src="http://127.0.0.1:${server.address().port}/pixel.png">${rows}`
  try {
    const script = join(root, 'answer.ps1')
    writeFileSync(script, ANSWER)
    const answer = spawn('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', script], {
      env: { ...process.env, SMOKE_PID: String(app.pid), SMOKE_PATH: target },
      stdio: ['ignore', 'ignore', 'pipe']
    })
    let said = ''
    answer.stderr.on('data', (chunk) => (said += chunk))
    const answered = new Promise((done, fail) => {
      answer.once('exit', (code) => (code === 0 ? done() : fail(new Error(`the save window was not answered ${said}`))))
    })
    const [path] = await Promise.all([page.call('chat.savePdf', 'plan.pdf', body), answered])
    must(path === target, path)
  } finally {
    server.close()
  }
  const pdf = readFileSync(target)
  must(pdf.subarray(0, 5).toString() === '%PDF-' && pdf.length > 5000, `${pdf.length} bytes`)
  must(web.served === 0, 'the page loaded an image')
  must(!readdirSync(data).some((name) => name.endsWith('.tmp')), 'the draft was left behind')
})

await check('closes without an error', async () => {
  must(page.errors.length === 0, page.errors)
  execFileSync('taskkill', ['/PID', String(app.pid)])
  await waitFor('the app to end', () => app.exitCode !== null)
  must(app.exitCode === 0, `it ended with ${app.exitCode}`)
})

/** Has the app make the folder a person's data is in. It then finds no project to work on. */
function useOwnData() {
  const env = { ...process.env }
  delete env.LOWERBEAM_DATA_DIR
  const { stderr } = spawnSync(program, ['run', '--task', 'x', '--project', join(root, 'none')], { encoding: 'utf8', env })
  must(existsSync(ownData), `the data is not in ${ownData}: ${stderr}`)
}

await check('uninstalls, and keeps the data', async () => {
  if (store) {
    if (!hasOwnData) useOwnData()
    removePackage()
    must(existsSync(ownData) || hasOwnData, `${ownData} is gone`)
  } else {
    // _? keeps it from working on in a copy of itself, which nothing could wait for.
    await run(join(place, 'uninstall.exe'), `/S _?=${place}`)
    must(!existsSync(join(place, 'lowerbeam.exe')), 'it is still there')
  }
  must(!isInstalled(), 'it is still in Installed apps')
  must(existsSync(join(data, 'settings.json')), 'the settings are gone')
})

// Windows asks nothing about the data when it removes a package.
if (!store && hasOwnData) console.log('  --   skipped deleting the data too: there is Lowerbeam data on this computer')
else if (!store)
  await check('uninstalls with the data when told to', async () => {
    await run(installer, `/S /D=${place}`)
    useOwnData()
    mkdirSync(join(ownData, 'conversations'), { recursive: true })
    writeFileSync(join(ownData, 'conversations', 'chat.json'), '{}')
    await run(join(place, 'uninstall.exe'), `/S /DELETEAPPDATA _?=${place}`)
    must(!existsSync(ownData), `${ownData} is still there`)
    must(existsSync(join(data, 'settings.json')), 'the folder named by LOWERBEAM_DATA_DIR is gone too')
  })

// Whatever failed, nothing is left behind.
if (app && app.exitCode === null) {
  try {
    execFileSync('taskkill', ['/F', '/T', '/PID', String(app.pid)], { stdio: 'ignore' })
  } catch {
    // It ended by itself.
  }
}
if (store) {
  if (isInstalled()) removePackage()
} else if (isInstalled() && existsSync(join(place, 'uninstall.exe'))) await run(join(place, 'uninstall.exe'), `/S _?=${place}`).catch(() => {})
if (!remembered && inRegistry(REMEMBERED)) execFileSync('reg', ['delete', REMEMBERED, '/f'], { stdio: 'ignore' })
if (!hasOwnData) rmSync(ownData, { recursive: true, force: true })
for (const name of policies) execFileSync('reg', ['delete', `${POLICIES}\\${name}`, '/v', 'lowerbeam.exe', '/f'], { stdio: 'ignore' })
if (process.env.SMOKE_KEEP) console.log(`kept ${root}`)
else rmSync(root, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 })
console.log(failed ? '\nfailed' : '\nall passed')
process.exit(failed ? 1 : 0)
