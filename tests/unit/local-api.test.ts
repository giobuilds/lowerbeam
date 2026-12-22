import assert from 'node:assert/strict'
import { authHeaders } from '@shared/chatClient.js'

let n = 0; const ok = (m: string) => { n++; console.log('  ok', m) }

console.log('the launch carries the binding and the key')
{
  assert.deepEqual(authHeaders('k'), { authorization: 'Bearer k' }); assert.deepEqual(authHeaders(null), {}); ok('clients send it as a Bearer token, or nothing')
}

console.log(`\n${n} assertions passed`)
