import assert from 'node:assert/strict'
import { OFFLINE_MESSAGE } from '@shared/network.js'

let n = 0
const ok = (message: string, fn?: () => void): void => {
  fn?.()
  n++
  console.log('  ok', message)
}

ok('the offline refusal is a sentence the window and tools can show', () => {
  assert.match(OFFLINE_MESSAGE, /Offline/)
})

console.log(`\n${n} assertions passed`)
