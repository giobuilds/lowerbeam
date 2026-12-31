import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
// @ts-expect-error a plain .mjs script, without type declarations
import { RULES, systemsFor } from '../../scripts/ci-paths.mjs'

let n = 0
const ok = (message: string): void => {
  n++
  console.log('  ok', message)
}
const reached = (...files: string[]): string => {
  const { linux, windows } = systemsFor(files)
  return [linux && 'linux', windows && 'windows'].filter(Boolean).join(' and ') || 'neither'
}

console.log('a change is tested on the systems it can reach')
{
  assert.equal(reached('src-tauri/src/platform/linux/sandbox.rs', 'scripts/smoke/linux.mjs', 'scripts/start-packages.sh'), 'linux')
  assert.equal(reached('src-tauri/src/platform/windows/sandbox.rs', 'src-tauri/windows/hooks.nsh', 'scripts/msix.mjs'), 'windows')
  ok('what one system has to itself, on that one')
  assert.equal(reached('src-tauri/src/platform/linux/shell.rs', 'src-tauri/src/platform/windows/shell.rs'), 'linux and windows')
  ok('a function added to both, on both')
  for (const file of ['src-tauri/src/coding.rs', 'src-tauri/src/platform/mod.rs', 'src/renderer/src/App.tsx', 'scripts/smoke/checks.mjs', 'package-lock.json', 'resources/measure/corpus/README.md', 'scripts/llama-windows.mjs', '.github/workflows/ci.yml']) {
    assert.equal(reached(file), 'linux and windows', file)
  }
  ok('what they share, on both')
  assert.equal(reached('README.md', 'CHANGELOG.md', 'src-tauri/README.md', 'tests/unit/url.test.ts', '.github/workflows/release.yml'), 'neither')
  assert.equal(reached(), 'neither')
  ok('docs and unit tests, on neither')
  assert.equal(reached('CHANGELOG.md', 'src-tauri/src/platform/windows/pdf.rs'), 'windows')
  ok('one file is enough')
}

console.log('\nthe rules keep up with the repository')
{
  const files = execFileSync('git', ['ls-files', '--cached', '--others', '--exclude-standard'], { encoding: 'utf8' }).split('\n').filter(Boolean)
  for (const [pattern] of RULES) assert.ok(files.some((file) => pattern.test(file)), `${pattern} fits no file`)
  ok('each of them fits a file, so nothing moved away from under it')

  const ci = readFileSync('.github/workflows/ci.yml', 'utf8')
  const scripts: Record<string, string> = JSON.parse(readFileSync('package.json', 'utf8')).scripts
  const named = (text: string): string[] => [...text.matchAll(/scripts\/[\w/-]+\.(?:mjs|sh)/g)].map(([file]) => file)
  // Runs on every pull request anyway, and is in no package.
  const everywhere = ['scripts/audit.mjs', 'scripts/release.mjs']
  const used = [...named(ci), ...[...ci.matchAll(/npm run ([\w:]+)/g)].flatMap(([, name]) => named(scripts[name!] ?? ''))]
  assert.ok(used.length > 3, String(used))
  for (const file of used.filter((file) => !everywhere.includes(file))) assert.notEqual(reached(file), 'neither', `${file} is used by a job that a change to it does not start`)
  ok('a script that a job runs starts that job when it changes')
}

console.log(`\n${n} assertions passed`)
