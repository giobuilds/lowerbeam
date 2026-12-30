import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
// @ts-expect-error a plain .mjs script, without type declarations
import { packageVersion } from '../../scripts/msix.mjs'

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

  const pin = JSON.parse(readFileSync(join(process.cwd(), 'src-tauri/windows/store/llama.json'), 'utf8'))
  assert.match(pin.tag, /^b\d+$/)
  assert.equal(pin.asset, `llama-${pin.tag}-bin-win-vulkan-x64.zip`)
  assert.match(pin.sha256, /^[0-9a-f]{64}$/)
  assert.ok(Number.isSafeInteger(pin.size) && pin.size > 0)
  ok('the llama.cpp in it is one official build, held to its sha256')
}

console.log(`\n${n} assertions passed`)
