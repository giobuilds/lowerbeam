#!/usr/bin/env node
/**
 * Makes the Microsoft Store package: the built app, with an official
 * llama.cpp build inside. Needs the Windows SDK and Visual Studio's C++ tools.
 *
 *   npm run tauri:store          builds the app, then packs it
 *   node scripts/msix.mjs        packs the app that is already built
 *
 * The package is src-tauri/target/release/bundle/msix/Lowerbeam_<version>_x64.msix.
 * It is not signed: the Store signs what it publishes. What went into it stays
 * in src-tauri/target/msix/app, which Windows can run in Developer Mode.
 */
import { copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { built, must, prepare, run } from './llama-windows.mjs'

const repo = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const source = join(repo, 'src-tauri/windows/store')
const work = join(repo, 'src-tauri/target/msix')
export const layout = join(work, 'app')

/** A tool of the newest Windows SDK here. */
export function sdk(tool) {
  const kits = join(process.env['ProgramFiles(x86)'] ?? 'C:\\Program Files (x86)', 'Windows Kits/10/bin')
  const versions = existsSync(kits) ? readdirSync(kits).filter((name) => existsSync(join(kits, name, 'x64', tool))) : []
  const newest = versions.sort((a, b) => a.localeCompare(b, 'en', { numeric: true })).at(-1)
  return join(kits, must(newest, `${tool} is missing: install the Windows SDK.`), 'x64', tool)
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
  const tag = await prepare()

  rmSync(layout, { recursive: true, force: true })
  cpSync(built, join(layout, 'llama.cpp'), { recursive: true })
  copyFileSync(program, join(layout, 'lowerbeam.exe'))
  cpSync(join(repo, 'resources/measure/corpus'), join(layout, 'measure/corpus'), { recursive: true })
  copyFileSync(join(repo, 'LICENSE'), join(layout, 'LICENSE.txt'))
  copyFileSync(join(repo, 'resources/NOTICES'), join(layout, 'NOTICES.txt'))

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
  console.log(`${target}\n${(statSync(target).size / 1e6).toFixed(1)} MB, with llama.cpp ${tag}`)
  if (manifest.includes('CN=00000000-0000-0000-0000-000000000000')) {
    console.log('It cannot go to the Store yet: put the identity from Partner Center in src-tauri/windows/store/AppxManifest.xml.')
  }
}

if (/scripts[\\/]msix\.mjs$/.test(process.argv[1] ?? '')) await pack()
