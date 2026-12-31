#!/usr/bin/env node
/**
 * Makes the Microsoft Store package: the built app, with an official
 * llama.cpp build inside. Needs the Windows SDK and Visual Studio's C++ tools.
 *
 *   npm run tauri:store          builds the app, then packs it
 *   node scripts/msix.mjs        packs the app that is already built
 *   node scripts/msix.mjs pin    moves windows/store/llama.json to the build
 *                                llama.cpp recommends now
 *
 * The package is src-tauri/target/release/bundle/msix/Lowerbeam_<version>_x64.msix.
 * It is not signed: the Store signs what it publishes. What went into it stays
 * in src-tauri/target/msix/app, which Windows can run in Developer Mode.
 */
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const repo = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const source = join(repo, 'src-tauri/windows/store')
const work = join(repo, 'src-tauri/target/msix')
export const layout = join(work, 'app')
const pinned = join(source, 'llama.json')
const RELEASES = 'https://github.com/ggml-org/llama.cpp/releases/download'
const API = 'https://api.github.com/repos/ggml-org/llama.cpp/releases'

const run = (program, args, options = {}) => execFileSync(program, args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], maxBuffer: 2 ** 26, ...options })
const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex')

function must(value, why) {
  if (!value) throw new Error(why)
  return value
}

async function get(url) {
  const res = await fetch(url, { headers: { 'user-agent': 'Lowerbeam-build' } })
  must(res.ok, `${url} answered ${res.status}`)
  return Buffer.from(await res.arrayBuffer())
}

/** The build the latest llama.cpp release points at, as the app itself chooses one. */
export async function recommended() {
  const { assets } = JSON.parse(await get(`${API}/latest`))
  const pointer = must(assets.find((asset) => asset.name === 'nightly-tag.txt'), 'The latest release names no build.')
  const tag = (await get(pointer.browser_download_url)).toString().trim()
  must(/^b\d+$/.test(tag), `${tag} is not a build tag.`)
  return { tag, release: JSON.parse(await get(`${API}/tags/${tag}`)) }
}

async function pin() {
  const { tag, release } = await recommended()
  const name = `llama-${tag}-bin-win-vulkan-x64.zip`
  const asset = must(release.assets.find((item) => item.name === name), `${tag} has no ${name}.`)
  const digest = must(/^sha256:([0-9a-f]{64})$/.exec(asset.digest ?? ''), `${name} has no sha256.`)[1]
  writeFileSync(pinned, JSON.stringify({ tag, asset: name, size: asset.size, sha256: digest }, null, 2) + '\n')
  console.log(`The Store package will have llama.cpp ${tag}.`)
}

/** The pinned archive, downloaded once and checked every time. */
async function archive({ tag, asset, size, sha256: digest }) {
  const file = join(work, 'downloads', asset)
  if (!existsSync(file)) {
    mkdirSync(dirname(file), { recursive: true })
    writeFileSync(file, await get(`${RELEASES}/${tag}/${asset}`))
  }
  const bytes = readFileSync(file)
  if (bytes.length !== size || sha256(bytes) !== digest) {
    rmSync(file)
    throw new Error(`${asset} is not the file llama.json names. It was deleted: try again.`)
  }
  return file
}

/** A tool of the newest Windows SDK here. */
export function sdk(tool) {
  const kits = join(process.env['ProgramFiles(x86)'] ?? 'C:\\Program Files (x86)', 'Windows Kits/10/bin')
  const versions = existsSync(kits) ? readdirSync(kits).filter((name) => existsSync(join(kits, name, 'x64', tool))) : []
  const newest = versions.sort((a, b) => a.localeCompare(b, 'en', { numeric: true })).at(-1)
  return join(kits, must(newest, `${tool} is missing: install the Windows SDK.`), 'x64', tool)
}

/** Visual C++'s runtime, which llama.cpp's archive leaves out and a new Windows does not have. */
function visualCpp() {
  const vswhere = join(process.env['ProgramFiles(x86)'] ?? 'C:\\Program Files (x86)', 'Microsoft Visual Studio/Installer/vswhere.exe')
  const found = run(vswhere, ['-latest', '-products', '*', '-find', 'VC\\Redist\\MSVC\\**\\x64\\Microsoft.VC*.CRT\\msvcp140.dll'])
  const files = found.split(/\r?\n/).filter((path) => path && !/\\(onecore|debug_nonredist)\\/i.test(path))
  return dirname(must(files.at(-1), 'The Visual C++ runtime is missing: install Visual Studio’s C++ tools.'))
}

/**
 * The Store wants a first number above 0, and the last one for itself. One is
 * added to the first, so 0.21.0 is 1.21.0.0, and 1.0.0 will still be newer.
 */
export function packageVersion(version) {
  const [major, minor, patch] = must(/^(\d+)\.(\d+)\.(\d+)$/.exec(version), `${version} cannot be a Store version.`).slice(1).map(Number)
  return `${major + 1}.${minor}.${patch}.0`
}

/** Every size Windows asks for, from the one icon. "Unplated" is without a square behind it, as in the taskbar. */
function icons() {
  const wanted = []
  for (const [name, side] of [['Square150x150Logo', 150], ['Square44x44Logo', 44], ['StoreLogo', 50]]) {
    for (const scale of [100, 125, 150, 200, 400]) wanted.push([`${name}.scale-${scale}.png`, Math.round((side * scale) / 100)])
  }
  for (const side of [16, 24, 32, 48, 256]) {
    for (const form of ['', '_altform-unplated', '_altform-lightunplated']) wanted.push([`Square44x44Logo.targetsize-${side}${form}.png`, side])
  }
  const drawn = join(work, 'icons')
  const sizes = [...new Set(wanted.map(([, side]) => side))]
  const tauri = join(repo, 'node_modules/@tauri-apps/cli/tauri.js')
  run(process.execPath, [tauri, 'icon', join(repo, 'src-tauri/icons/icon.png'), '--output', drawn, ...sizes.flatMap((side) => ['--png', String(side)])])
  mkdirSync(join(layout, 'Assets'))
  for (const [name, side] of wanted) copyFileSync(join(drawn, `${side}x${side}.png`), join(layout, 'Assets', name))
}

async function pack() {
  const program = join(repo, 'src-tauri/target/release/lowerbeam.exe')
  must(existsSync(program), 'The app is not built. Run npm run tauri:store.')
  const { version } = JSON.parse(readFileSync(join(repo, 'package.json'), 'utf8'))
  const llama = JSON.parse(readFileSync(pinned, 'utf8'))
  const zip = await archive(llama)

  rmSync(layout, { recursive: true, force: true })
  mkdirSync(join(layout, 'llama.cpp'), { recursive: true })
  copyFileSync(program, join(layout, 'lowerbeam.exe'))
  cpSync(join(repo, 'resources/measure/corpus'), join(layout, 'measure/corpus'), { recursive: true })
  copyFileSync(join(repo, 'LICENSE'), join(layout, 'LICENSE.txt'))
  copyFileSync(join(repo, 'resources/NOTICES'), join(layout, 'NOTICES.txt'))

  // Windows' own tar, which reads zip files. Another one may come first in PATH.
  const llamaDir = join(layout, 'llama.cpp')
  run(join(process.env.SystemRoot ?? 'C:\\Windows', 'System32/tar.exe'), ['-xf', zip, '-C', llamaDir])
  // llama.exe has every command the app uses. The others are not needed.
  for (const name of readdirSync(llamaDir)) {
    if (name.endsWith('.exe') && name !== 'llama.exe') rmSync(join(llamaDir, name))
  }
  const runtime = visualCpp()
  for (const name of ['msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll']) copyFileSync(join(runtime, name), join(llamaDir, name))
  const built = run(join(llamaDir, 'llama.exe'), ['version'], { stdio: ['ignore', 'pipe', 'ignore'] })
  must(built.includes(`build ${llama.tag.slice(1)}`), `llama.exe says it is ${built.trim()}, not ${llama.tag}.`)
  writeFileSync(join(llamaDir, 'LICENSES.txt'), run(join(llamaDir, 'llama.exe'), ['licenses']))

  icons()
  const manifest = readFileSync(join(source, 'AppxManifest.xml'), 'utf8')
  must(manifest.split(' Version="0.0.0.0"').length === 2, 'AppxManifest.xml has no version to fill in.')
  writeFileSync(join(layout, 'AppxManifest.xml'), manifest.replace(' Version="0.0.0.0"', ` Version="${packageVersion(version)}"`))

  // The index that names the right icon for a screen. Left whole: by default it is split by screen scale.
  const makepri = sdk('makepri.exe')
  const config = join(work, 'priconfig.xml')
  run(makepri, ['createconfig', '/cf', config, '/dq', 'en-US', '/o'])
  const whole = readFileSync(config, 'utf8').replace(/<packaging>[\s\S]*?<\/packaging>/, '')
  writeFileSync(config, whole)
  run(makepri, ['new', '/pr', layout, '/cf', config, '/mn', join(layout, 'AppxManifest.xml'), '/of', join(layout, 'resources.pri'), '/o'])

  const target = join(repo, 'src-tauri/target/release/bundle/msix', `Lowerbeam_${version}_x64.msix`)
  mkdirSync(dirname(target), { recursive: true })
  run(sdk('makeappx.exe'), ['pack', '/o', '/d', layout, '/p', target])
  console.log(`${target}\n${(statSync(target).size / 1e6).toFixed(1)} MB, with llama.cpp ${llama.tag}`)
  if (manifest.includes('CN=00000000-0000-0000-0000-000000000000')) {
    console.log('It cannot go to the Store yet: put the identity from Partner Center in src-tauri/windows/store/AppxManifest.xml.')
  }
}

if (/scripts[\\/]msix\.mjs$/.test(process.argv[1] ?? '')) {
  must(process.platform === 'win32' || process.argv[2] === 'pin', 'The Store package can only be made on Windows.')
  await (process.argv[2] === 'pin' ? pin() : pack())
}
