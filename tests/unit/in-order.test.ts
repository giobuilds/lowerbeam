import assert from 'node:assert/strict'
import { inOrder } from '../../src/shared/inOrder.js'

let n = 0
const ok = (m: string) => {
  n++
  console.log('  ok', m)
}

const later = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms))

console.log('slot calls in the order asked')
{
  const slotWork = inOrder()
  const log: string[] = []
  const leave = slotWork(async () => {
    log.push('save A: start')
    await later(30)
    log.push('save A: done')
    return true
  })
  const prepare = slotWork(async () => {
    log.push('place B')
    return { slot: 0 }
  })
  assert.deepEqual(await Promise.all([leave, prepare]), [true, { slot: 0 }])
  assert.deepEqual(log, ['save A: start', 'save A: done', 'place B'])
  ok('a quick prepare waits for the slow save asked before it')
}
{
  const slotWork = inOrder()
  const failed = slotWork(async () => {
    throw new Error('server gone')
  })
  await assert.rejects(failed, /server gone/)
  assert.equal(await slotWork(async () => 'next'), 'next')
  ok('a failed call does not hold up the next')
}

console.log(`\n${n} assertions passed`)
