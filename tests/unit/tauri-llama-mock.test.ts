import assert from 'node:assert/strict'
import { createLlamaMock } from '../../src/renderer/src/tauri/llamaMock.js'

let n = 0
const ok = (m: string): void => {
  n++
  console.log('  ok', m)
}

const api = createLlamaMock()

const status = await api.server.status()
assert.equal(status.phase, 'stopped')
ok('server.status is stopped')

const binary = await api.binary.info()
assert.equal(binary.path, '')
assert.deepEqual(await api.binary.list(), [])
assert.equal(await api.official.managed(), null)
ok('binary and official build look like a first run')

assert.deepEqual(await api.models.list(), [])
assert.deepEqual(await api.downloads.list(), [])
assert.deepEqual(await api.chat.list(), [])
assert.deepEqual(await api.logs.since(0), [])
ok('library, downloads, chats and logs start empty')

const created = await api.chat.create('', [])
assert.equal(created.messages.length, 0)
assert.equal((await api.chat.list()).length, 1)
ok('creating a chat returns a conversation the sidebar can list')

assert.equal((await api.coding.list()).runs.length, 0)
assert.equal((await api.coding.capability()).state, 'none')
assert.equal((await api.coding.sandbox()).ok, false)
ok('coding tab can initialise without a backend')

assert.equal(await api.settings.theme(), 'system')
assert.deepEqual(await api.settings.memory(), { userNote: '', memoryNote: '' })
assert.equal((await api.network.get()).offline, false)
assert.equal((await api.app.about()).name, 'Lowerbeam')
assert.equal((await api.update.state()).phase, 'unsupported')
assert.equal((await api.data.usage()).total, 0)
assert.equal((await api.mcp.list()).configs.length, 0)
assert.equal(await api.search.getBackend(), '')
assert.deepEqual(await api.tools.list(), [])
assert.equal(await api.machine.profile().then((p) => p.cpuAssumed), true)
assert.equal(await api.bench.state(), null)
ok('settings, about, network and tuning initialise')

for (const off of [
  api.server.onStatus(() => {}),
  api.logs.onChanged(() => {}),
  api.official.onProgress(() => {}),
  api.official.onUpdate(() => {}),
  api.downloads.onChanged(() => {}),
  api.contextMenu.onShow(() => {}),
  api.menu.onAction(() => {}),
  api.models.onMeasureSpeculationProgress(() => {}),
  api.bench.onChanged(() => {}),
  api.update.onChanged(() => {}),
  api.coding.onMeasure(() => {}),
  api.coding.onEvent(() => {}),
  api.coding.onRunsChanged(() => {}),
  api.reader.onChanged(() => {}),
  api.mcp.onChanged(() => {}),
  api.network.onChanged(() => {})
]) {
  assert.equal(typeof off, 'function')
  off()
}
ok('every subscription returns a no-op unsubscribe')

console.log(`${n} assertions passed`)
