import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
// @ts-expect-error a plain .mjs script, without type declarations
import { packageVersion } from '../../scripts/msix.mjs'
// @ts-expect-error a plain .mjs script, without type declarations
import { SYSTEM } from '../../scripts/llama-linux.mjs'

let n = 0
const ok = (message: string): void => {
  n++
  console.log('  ok', message)
}

console.log('the Microsoft Store package')
{
  assert.equal(packageVersion('0.21.0'), '1.21.0.0')
  assert.equal(packageVersion('1.0.0'), '2.0.0.0')
  ok('its first number is above 0, its last is left to the Store, and 1.0.0 is newer than 0.21.0')
  assert.throws(() => packageVersion('0.21.0-beta.1'))
  ok('a version the Store cannot hold is refused')

  const pin = JSON.parse(readFileSync(join(process.cwd(), 'src-tauri/windows/llama.json'), 'utf8'))
  assert.match(pin.tag, /^b\d+$/)
  assert.equal(pin.asset, `llama-${pin.tag}-bin-win-vulkan-x64.zip`)
  assert.match(pin.sha256, /^[0-9a-f]{64}$/)
  assert.ok(Number.isSafeInteger(pin.size) && pin.size > 0)
  ok('the llama.cpp in it and in the installer is one official build, held to its sha256')
}

console.log('\nthe llama.cpp for the Linux packages')
{
  const pinOf = (path: string): any => JSON.parse(readFileSync(join(process.cwd(), 'src-tauri', path), 'utf8'))
  const pin = pinOf('linux/llama.json')
  assert.match(pin.commit, /^[0-9a-f]{40}$/)
  assert.match(pin.vulkanHeaders.commit, /^[0-9a-f]{40}$/)
  assert.match(pin.page, /^[0-9a-f]{64}$/)
  ok('all that is fetched for it is held to a commit or a sha256')
  assert.equal(pin.tag, pinOf('windows/llama.json').tag)
  ok('it is the same build as on Windows: move both pins together')
  const has = (library: string): boolean => SYSTEM.some((known: RegExp) => known.test(library))
  assert.deepEqual(['libc.so.6', 'libstdc++.so.6', 'libvulkan.so.1', 'ld-linux-x86-64.so.2'].filter((library) => !has(library)), [])
  assert.deepEqual(['libssl.so.3', 'libcrypto.so.3', 'libcurl.so.4', 'libgomp.so.1', 'libcrypt.so.1', 'libmtmd.so.1'].filter(has), [])
  ok('it may not need OpenSSL, or anything else a system can be without')
}

console.log(`\n${n} assertions passed`)
