import assert from 'node:assert/strict'
import { buildName, buildOrigin, downloadRecovery, showFirstRunOffer } from '../../src/shared/llamaOffer.js'
import { llamaInstallSchema } from '../../src/shared/schema.js'

let n = 0
const ok = (message: string): void => {
  n++
  console.log('  ok', message)
}

console.log('when a binary is already there')
{
  assert.equal(showFirstRunOffer(''), true)
  assert.equal(showFirstRunOffer('/usr/bin/llama'), false)
  ok('a found binary is not offered a download, so nothing is requested until Download is clicked')

  assert.equal(buildName('0.6.0-dev (build 11429, commit abc)'), 'b11429')
  assert.equal(buildName('0.4.0'), '0.4.0')
  const included = { path: '/usr/lib/Lowerbeam/llama.cpp/llama', only: false }
  const managed = { tag: 'b11429', backend: 'cpu' as const, path: '/data/llama.cpp/llama', digest: '', installedAt: '' }
  const origin = (path: string): string | null => buildOrigin({ path }, included, managed)
  assert.equal(origin(included.path), 'Included with Lowerbeam')
  assert.equal(origin(managed.path), 'Official, CPU')
  assert.equal(origin('/usr/bin/llama'), null)
  ok('a build goes by its number, and says whether it was included, downloaded here or your own')

  const offline = downloadRecovery("Couldn't reach GitHub.", { backend: 'vulkan', channel: 'pinned' })
  assert.equal(offline.retry, true)
  assert.equal(offline.newest, false)
  assert.equal(offline.cpu, false)
  const pointer = downloadRecovery(
    'The latest release has no nightly-tag.txt, so the pinned build could not be chosen.',
    { backend: 'vulkan', channel: 'pinned' }
  )
  assert.equal(pointer.newest, true)
  assert.equal(
    downloadRecovery('The latest release has no nightly-tag.txt, so the pinned build could not be chosen.', {
      backend: 'vulkan',
      channel: 'newest'
    }).newest,
    false
  )
  // The person installs what is missing, and tries again.
  assert.equal(downloadRecovery('llama.cpp needs OpenSSL 3 (libssl.so.3), which is not on this system.', { backend: 'cpu', channel: 'pinned' }).retry, true)
  assert.equal(downloadRecovery('No Vulkan GPU was found.', { backend: 'vulkan', channel: 'pinned' }).cpu, true)
  assert.equal(downloadRecovery('No Vulkan GPU was found.', { backend: 'cpu', channel: 'pinned' }).cpu, false)
  assert.equal(downloadRecovery('Download cancelled.', { backend: 'cpu', channel: 'pinned' }).retry, true)
  assert.equal(
    downloadRecovery('The download stalled. Try again and it will resume.', { backend: 'vulkan', channel: 'pinned' }).retry,
    true
  )
  ok('a failure offers retry, the newest build, or the CPU build')
}

console.log('\nwhat the window may ask')
{
  assert.deepEqual(llamaInstallSchema.parse({ backend: 'cpu', channel: 'newest' }), {
    backend: 'cpu',
    channel: 'newest'
  })
  assert.throws(() =>
    llamaInstallSchema.parse({ backend: 'vulkan', channel: 'pinned', url: 'https://evil.example/a.tar.gz' })
  )
  assert.throws(() => llamaInstallSchema.parse({ backend: 'rocm', channel: 'pinned' }))
  ok('a download request is a backend and a channel, and a URL is rejected')
}

console.log(`\n${n} assertions passed`)
