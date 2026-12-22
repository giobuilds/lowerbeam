import assert from 'node:assert/strict'
import {
  LLAMA_CHECK_INTERVAL_MS,
  LLAMA_UPDATE_LABEL,
  checkDue,
  llamaUpdateView,
  newerOfficialBuild,
  offerSentence,
  rollbackSentence,
  tagBuildNumber,
  updateCheckApplies
} from '../../src/shared/llamaOffer.js'
import { llamaOfferSchema, llamaUpdateSetSchema } from '../../src/shared/schema.js'

let n = 0
const ok = (message: string): void => {
  n++
  console.log('  ok', message)
}

const DAY = '2026-10-11T00:00:00.000Z'

console.log('what a newer build is')
{
  assert.equal(LLAMA_UPDATE_LABEL, 'Check for newer official llama.cpp builds (once a day)')
  assert.equal(offerSentence('b11430'), 'llama.cpp b11430 is available')
  assert.equal(rollbackSentence('b11429'), 'Go back to b11429')
  assert.equal(tagBuildNumber('b11429'), 11429)
  assert.equal(tagBuildNumber('b1'), 1)
  assert.equal(tagBuildNumber('latest'), null)
  assert.equal(tagBuildNumber('build 11429'), null)
  assert.equal(newerOfficialBuild(11429, 11430), 11430)
  assert.equal(newerOfficialBuild(11429, 11429), null)
  assert.equal(newerOfficialBuild(11429, 11428), null)
  assert.equal(newerOfficialBuild(null, 11430), null)
  assert.equal(newerOfficialBuild(11429, null), null)
  ok('a newer build number is offered, and an equal, older or missing one is not')

  assert.equal(updateCheckApplies({ enabled: false, currentPath: '/m', managedPath: '/m' }), false)
  assert.equal(updateCheckApplies({ enabled: true, currentPath: '/own', managedPath: '/m' }), false)
  assert.equal(updateCheckApplies({ enabled: true, currentPath: '/m', managedPath: '/m' }), true)
  assert.equal(updateCheckApplies({ enabled: true, currentPath: '', managedPath: null }), false)
  const now = Date.parse(DAY)
  assert.equal(checkDue(null, now), true)
  assert.equal(checkDue('not-a-date', now), true)
  assert.equal(checkDue(DAY, now + LLAMA_CHECK_INTERVAL_MS - 1), false)
  assert.equal(checkDue(DAY, now + LLAMA_CHECK_INTERVAL_MS), true)
  ok('the check applies only to the managed build, and at most once a day')

  const managed = { tag: 'b2', path: '/m/llama', backend: 'vulkan' as const }
  const offer = { tag: 'b3', backend: 'vulkan' as const }
  const rollback = { tag: 'b1', path: '/old/llama' }
  assert.deepEqual(
    llamaUpdateView({ enabled: true, currentPath: '/m/llama', managed, offer, rollback: null }),
    { enabled: true, offerTag: 'b3', rollbackTag: null }
  )
  assert.deepEqual(
    llamaUpdateView({ enabled: false, currentPath: '/m/llama', managed, offer, rollback }),
    { enabled: false, offerTag: null, rollbackTag: 'b1' }
  )
  assert.deepEqual(
    llamaUpdateView({ enabled: true, currentPath: '/usr/bin/llama', managed, offer, rollback }),
    { enabled: true, offerTag: null, rollbackTag: null }
  )
  assert.equal(
    llamaUpdateView({
      enabled: true,
      currentPath: '/m/llama',
      managed,
      offer: { tag: 'b2', backend: 'vulkan' },
      rollback: null
    }).offerTag,
    null
  )
  ok('the offer is hidden for a build the person chose, and when the check is off')

  assert.equal(llamaUpdateSetSchema.parse('on'), 'on')
  assert.equal(llamaUpdateSetSchema.parse('off'), 'off')
  assert.throws(() => llamaUpdateSetSchema.parse('vulkan'))
  assert.throws(() => llamaUpdateSetSchema.parse({ url: 'https://evil.example/a.tar.gz' }))
  assert.throws(() => llamaOfferSchema.parse({ tag: 'b1', backend: 'vulkan', url: 'https://evil.example/a.tar.gz' }))
  ok('turning the check on or off is the only word the window may send')
}

console.log(`\n${n} assertions passed`)
