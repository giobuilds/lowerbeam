#!/usr/bin/env node
/**
 * Builds the llama.cpp that goes into the Linux packages.
 *
 *   npm run llama:build                  into out/llama.cpp, unless it is there
 *   node scripts/llama-linux.mjs pin     moves src-tauri/linux/llama.json to the
 *                                        build llama.cpp recommends now
 *
 * It is llama.cpp's own source, unchanged, built as its Vulkan release is, with
 * one difference: without OpenSSL. The official program needs OpenSSL 3, which
 * some systems no longer come with. Only llama.cpp's own downloads use it, and
 * Lowerbeam downloads models itself.
 *
 * Everything fetched is held to a commit or a sha256: the source, the Vulkan
 * headers and llama.cpp's web page here, the shader compiler by llama.cpp.
 *
 * Needs git, CMake, Ninja, a C++ compiler and the Vulkan loader's development
 * files. The programs need a glibc as new as that of the system they are built
 * on, so what is released is built on the one CI names.
 */
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, realpathSync, renameSync, rmSync, writeFileSync } from 'node:fs'
import { basename, dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { recommended } from './llama-windows.mjs'

const script = fileURLToPath(import.meta.url)
const repo = resolve(dirname(script), '..')
const pinned = join(repo, 'src-tauri/linux/llama.json')
const work = join(repo, 'out/llama-work')
export const built = join(repo, 'out/llama.cpp')

const LLAMA = 'https://github.com/ggml-org/llama.cpp'
const HEADERS = 'https://github.com/KhronosGroup/Vulkan-Headers'
const page = (tag) => `https://huggingface.co/buckets/ggml-org/llama-ui/resolve/${tag}/dist.tar.gz?download=true`

/** What a system has, or its graphics driver brings. Anything else would be missing somewhere. */
export const SYSTEM = [/^ld-linux-x86-64\.so/, /^lib(c|m|gcc_s|stdc\+\+|vulkan)\.so/]

const read = (program, args, options = {}) => execFileSync(program, args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], maxBuffer: 2 ** 26, ...options })
const show = (program, args) => execFileSync(program, args, { stdio: 'inherit' })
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

/** The commit a tag stands for. An annotated tag has a line of its own for it. */
function commitOf(repository, tag) {
  const lines = read('git', ['ls-remote', repository, `refs/tags/${tag}`, `refs/tags/${tag}^{}`]).trim().split('\n')
  return must(/^([0-9a-f]{40})\s/.exec(lines.at(-1)), `${repository} has no ${tag}.`)[1]
}

async function pin() {
  const { vulkanHeaders } = JSON.parse(readFileSync(pinned, 'utf8'))
  const { tag } = await recommended()
  const next = { tag, commit: commitOf(LLAMA, tag), page: sha256(await get(page(tag))), vulkanHeaders: { tag: vulkanHeaders.tag, commit: commitOf(HEADERS, vulkanHeaders.tag) } }
  writeFileSync(pinned, JSON.stringify(next, null, 2) + '\n')
  console.log(`The Linux packages will have llama.cpp ${tag}.`)
}

function fetchSource(repository, { tag, commit }, into) {
  show('git', ['-c', 'advice.detachedHead=false', 'clone', '--quiet', '--depth', '1', '--branch', tag, repository, into])
  const got = read('git', ['-C', into, 'rev-parse', 'HEAD']).trim()
  must(got === commit, `${tag} of ${repository} is now ${got}, not ${commit}.`)
}

/** The libraries that the programs in a folder ask for and that are not in it. */
export function wanted(folder) {
  const files = readdirSync(folder).filter((name) => name === 'llama' || name.includes('.so'))
  const needed = files.flatMap((name) => [...read('objdump', ['-p', join(folder, name)]).matchAll(/^\s*NEEDED\s+(\S+)/gm)].map(([, library]) => library))
  return [...new Set(needed)].filter((library) => !files.includes(library)).sort()
}

async function build() {
  const llama = JSON.parse(readFileSync(pinned, 'utf8'))
  const stamp = sha256(Buffer.concat([readFileSync(pinned), readFileSync(script)]))
  if (existsSync(join(built, '.stamp')) && readFileSync(join(built, '.stamp'), 'utf8') === stamp) {
    console.log(`llama.cpp ${llama.tag} is already in ${built}.`)
    return
  }
  rmSync(work, { recursive: true, force: true })
  mkdirSync(work, { recursive: true })
  const [source, headers, out, ready] = ['source', 'vulkan', 'build', 'ready'].map((name) => join(work, name))

  fetchSource(LLAMA, llama, source)
  fetchSource(HEADERS, llama.vulkanHeaders, headers)
  // Found in this folder, it is used, and nothing is downloaded for it.
  const web = await get(page(llama.tag))
  must(sha256(web) === llama.page, `The web page of ${llama.tag} is not the one llama.json names.`)
  writeFileSync(join(work, 'page.tar.gz'), web)
  const dist = join(source, 'ui/apps/chat/dist')
  mkdirSync(dist)
  read('tar', ['-xzf', join(work, 'page.tar.gz'), '-C', dist])

  show('cmake', [
    '-S', source, '-B', out, '-G', 'Ninja',
    '-DCMAKE_BUILD_TYPE=Release',
    // As llama.cpp's own release, but for what this app has no use for: RPC,
    // the examples, and a tool that comes as a program built elsewhere.
    '-DCMAKE_INSTALL_RPATH=$ORIGIN',
    '-DCMAKE_BUILD_WITH_INSTALL_RPATH=ON',
    '-DGGML_BACKEND_DL=ON',
    '-DGGML_NATIVE=OFF',
    '-DGGML_CPU_ALL_VARIANTS=ON',
    '-DGGML_VULKAN=ON',
    '-DLLAMA_BUILD_EXAMPLES=OFF',
    '-DLLAMA_BUILD_TESTS=OFF',
    '-DLLAMA_USE_PREBUILT_UI=OFF',
    '-DLLAMA_OPENSSL=OFF',
    // An older system's headers would leave out faster code without a word.
    `-DVulkan_INCLUDE_DIR=${join(headers, 'include')}`,
    // Counted from the history, which was not fetched.
    `-DLLAMA_BUILD_NUMBER=${llama.tag.slice(1)}`,
    `-DLLAMA_BUILD_COMMIT=${llama.commit.slice(0, 9)}`
  ])
  show('cmake', ['--build', out, '--target', 'llama-app'])

  mkdirSync(ready)
  const bin = join(out, 'bin')
  // One file for each library, by the name the others ask for it.
  const libraries = new Map()
  for (const name of readdirSync(bin).filter((name) => name.includes('.so'))) {
    const file = realpathSync(join(bin, name))
    const asked = /^\s*SONAME\s+(\S+)/m.exec(read('objdump', ['-p', file]))?.[1]
    libraries.set(file, asked ?? basename(file))
  }
  for (const [file, name] of [...libraries, [join(bin, 'llama'), 'llama']]) {
    copyFileSync(file, join(ready, name))
    read('strip', ['--strip-unneeded', join(ready, name)])
  }
  // Not on every system: a bare Debian or Ubuntu is without it.
  const gomp = read(process.env.CXX ?? 'g++', ['-print-file-name=libgomp.so.1']).trim()
  copyFileSync(realpathSync(must(gomp.startsWith('/') && gomp, 'The compiler has no libgomp.so.1.')), join(ready, 'libgomp.so.1'))
  check(ready, llama)

  // `llama licenses` leaves out what comes with the shader compiler.
  const parts = join(out, 'vk-shaderc/_deps')
  const more = [['glslang', 'glslang-src/LICENSE.txt'], ['SPIRV-Tools', 'spirv-tools-src/LICENSE'], ['SPIRV-Headers', 'spirv-headers-src/LICENSE'], ['Vulkan-Headers', join(headers, 'LICENSE.md')]]
  // Where Debian and Ubuntu keep it, and the packages are built on Ubuntu.
  const gompLicence = '/usr/share/doc/libgomp1/copyright'
  if (existsSync(gompLicence)) more.push(['libgomp', gompLicence])
  else console.warn('The licence of libgomp was not found, so do not hand this build out.')
  const texts = more.map(([name, file]) => `License for ${name}\n${'='.repeat(12 + name.length)}\n\n${readFileSync(resolve(parts, file), 'utf8')}`)
  writeFileSync(join(ready, 'LICENSES.txt'), [read(join(ready, 'llama'), ['licenses']), ...texts].join('\n'))

  writeFileSync(join(ready, '.stamp'), stamp)
  rmSync(built, { recursive: true, force: true })
  renameSync(ready, built)
  rmSync(work, { recursive: true, force: true })
  console.log(`llama.cpp ${llama.tag} is in ${built}.`)
}

/** That it is what was asked for, and starts where nothing was installed for it. */
function check(folder, { tag }) {
  const files = readdirSync(folder)
  must(files.includes('libggml-vulkan.so'), 'It was built without Vulkan.')
  const processors = files.filter((name) => name.startsWith('libggml-cpu-'))
  must(processors.includes('libggml-cpu-x64.so') && processors.includes('libggml-cpu-haswell.so') && processors.length > 10, `It is not built for every processor: ${processors.join(', ')}`)
  const foreign = wanted(folder).filter((library) => !SYSTEM.some((known) => known.test(library)))
  must(foreign.length === 0, `It needs what a system may not have: ${foreign.join(', ')}`)
  const said = read(join(folder, 'llama'), ['version'])
  must(said.includes(`build ${tag.slice(1)}`), `It says it is ${said.trim()}, not ${tag}.`)
}

if (/scripts[\\/]llama-linux\.mjs$/.test(process.argv[1] ?? '')) {
  if (process.argv[2] === 'pin') await pin()
  else {
    must(process.platform === 'linux' && process.arch === 'x64', 'This builds for Linux on x86_64, and there only.')
    await build()
  }
}
