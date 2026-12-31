#!/usr/bin/env node
/**
 * Gets the llama.cpp that goes into the Windows installer and the Microsoft
 * Store package.
 *
 *   npm run llama:get                      into out/llama.cpp, unless it is there
 *   node scripts/llama-windows.mjs pin     moves src-tauri/windows/llama.json to
 *                                          the build llama.cpp recommends now
 *
 * It is llama.cpp's own Vulkan release, held to a sha256 and left as it is,
 * without the programs the app does not start and with Visual C++'s runtime,
 * which it needs and a new Windows does not have. That comes from Visual
 * Studio's C++ tools, which building the app takes too.
 */
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const script = fileURLToPath(import.meta.url)
const repo = resolve(dirname(script), '..')
const pinned = join(repo, 'src-tauri/windows/llama.json')
export const built = join(repo, 'out/llama.cpp')
/** What `built` was made from. Beside it, so that it is in no package. */
const stamp = join(repo, 'out/llama.cpp.stamp')
const RELEASES = 'https://github.com/ggml-org/llama.cpp/releases/download'
const API = 'https://api.github.com/repos/ggml-org/llama.cpp/releases'

export const run = (program, args, options = {}) => execFileSync(program, args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], maxBuffer: 2 ** 26, ...options })
const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex')

export function must(value, why) {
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
  console.log(`The Windows packages will have llama.cpp ${tag}.`)
}

/** The pinned archive, downloaded once and checked every time. */
async function archive({ tag, asset, size, sha256: digest }) {
  const file = join(repo, 'out/llama-work', asset)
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

function visualCpp() {
  const vswhere = join(process.env['ProgramFiles(x86)'] ?? 'C:\\Program Files (x86)', 'Microsoft Visual Studio/Installer/vswhere.exe')
  const found = run(vswhere, ['-latest', '-products', '*', '-find', 'VC\\Redist\\MSVC\\**\\x64\\Microsoft.VC*.CRT\\msvcp140.dll'])
  const files = found.split(/\r?\n/).filter((path) => path && !/\\(onecore|debug_nonredist)\\/i.test(path))
  return dirname(must(files.at(-1), 'The Visual C++ runtime is missing: install Visual Studio’s C++ tools.'))
}

/** Fills out/llama.cpp, unless what is there was made from the same. Says which build it is. */
export async function prepare() {
  must(process.platform === 'win32', 'The llama.cpp for Windows can only be put together on Windows.')
  const llama = JSON.parse(readFileSync(pinned, 'utf8'))
  const from = sha256(Buffer.concat([readFileSync(pinned), readFileSync(script)]))
  if (existsSync(built) && existsSync(stamp) && readFileSync(stamp, 'utf8') === from) {
    console.log(`llama.cpp ${llama.tag} is already in ${built}.`)
    return llama.tag
  }
  const zip = await archive(llama)
  rmSync(stamp, { force: true })
  rmSync(built, { recursive: true, force: true })
  mkdirSync(built, { recursive: true })
  // Windows' own tar, which reads zip files. Another one may come first in PATH.
  run(join(process.env.SystemRoot ?? 'C:\\Windows', 'System32/tar.exe'), ['-xf', zip, '-C', built])
  // llama.exe has every command the app uses. The others are not needed.
  for (const name of readdirSync(built)) {
    if (name.endsWith('.exe') && name !== 'llama.exe') rmSync(join(built, name))
  }
  const runtime = visualCpp()
  for (const name of ['msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll']) copyFileSync(join(runtime, name), join(built, name))
  const says = run(join(built, 'llama.exe'), ['version'], { stdio: ['ignore', 'pipe', 'ignore'] })
  must(says.includes(`build ${llama.tag.slice(1)}`), `llama.exe says it is ${says.trim()}, not ${llama.tag}.`)
  writeFileSync(join(built, 'LICENSES.txt'), run(join(built, 'llama.exe'), ['licenses']))
  writeFileSync(stamp, from)
  console.log(`llama.cpp ${llama.tag} is in ${built}.`)
  return llama.tag
}

if (/scripts[\\/]llama-windows\.mjs$/.test(process.argv[1] ?? '')) await (process.argv[2] === 'pin' ? pin() : prepare())
