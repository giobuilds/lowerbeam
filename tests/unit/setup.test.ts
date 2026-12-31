import assert from 'node:assert/strict'
import type { DownloadJob, GraphicsView, HfFile, ModelEntryView, ServerStatus } from '../../src/shared/types.js'
import { starters } from '../../src/shared/starterModels.js'
import { createLlamaMock } from '../../src/renderer/src/tauri/llamaMock.js'

let n = 0
const ok = (m: string): void => {
  n++
  console.log('  ok', m)
}
const settle = (): Promise<void> => new Promise((done) => setTimeout(done, 5))

// ---- an app with nothing behind it: what it is asked is written down
const llama = createLlamaMock()
Object.assign(globalThis, { window: { llama } })
const { useSetupStore, computerOf, modelsHere } = await import('../../src/renderer/src/state/setupStore.js')
const { useDownloadStore } = await import('../../src/renderer/src/state/downloadStore.js')
const { useServerStore } = await import('../../src/renderer/src/state/serverStore.js')

const computer = { cardMiB: 8192, ramMiB: 32768 }
const offer = starters(computer)[0]!
const FILES = [
  { path: offer.file, size: offer.bytes },
  { path: 'mmproj-F16.gguf', size: offer.imageBytes }
] as HfFile[]
const model = (fileName: string, fileSize: number, more: Partial<ModelEntryView> = {}): ModelEntryView =>
  ({ path: `/models/${fileName}`, fileName, fileSize, name: fileName, hasChatTemplate: true, isProjector: false, mtimeMs: 1, ...more }) as ModelEntryView

let asked: string[] = []
let jobs: DownloadJob[] = []
let library: ModelEntryView[] = []
let status = (await llama.server.status()) as ServerStatus
let graphics: GraphicsView = await llama.graphics.state()
let startsAs: Partial<ServerStatus> = { phase: 'ready' }
const says = (patch: Partial<ServerStatus>): void => {
  status = { ...status, ...patch }
  useServerStore.setState({ status })
}
const job = (id: string, patch: Partial<DownloadJob>): void => {
  jobs = jobs.map((one) => (one.id === id ? { ...one, ...patch } : one))
  useDownloadStore.setState({ jobs })
}

llama.setup.done = async () => (asked.push('done'), null)
llama.models.rescan = async () => library
llama.downloads.files = async () => FILES
llama.downloads.list = async () => jobs
llama.downloads.start = async (repo, file, expectedBytes) => {
  asked.push(`download ${file}`)
  const made = (id: string, name: string, state: DownloadJob['state'], bytes: number): DownloadJob => ({
    id, repo, file: name, expectedBytes: bytes, receivedBytes: 0, state, error: null, modelPath: null, startedAt: Date.now(), finishedAt: null
  })
  // The app adds the file for images behind the model by itself.
  jobs = [made(`${file}-${asked.length}`, file, 'running', expectedBytes), made(`image-${asked.length}`, 'mmproj-F16.gguf', 'queued', 5), ...jobs]
  return jobs[0]!
}
llama.downloads.cancel = async (id) => {
  asked.push(`cancel ${jobs.find((one) => one.id === id)?.file}`)
  job(id, { state: 'cancelled' })
  return null
}
llama.graphics.state = async () => graphics
llama.graphics.test = async (path) => {
  asked.push(`compare ${path}`)
  graphics = { ...graphics, uses: 'processor', test: { model: path, llama: 'b1', graphics: null, processor: { prompt: 1, generation: 1 }, at: 1 } }
  return graphics
}
llama.server.start = async (config) => {
  asked.push(`start ${config.modelPath}`)
  setTimeout(() => says(startsAs), 2)
  return { ...status, phase: 'starting', pid: 7 }
}
llama.server.stop = async () => {
  asked.push('stop')
  status = { ...status, phase: 'stopped', pid: null }
  return status
}
llama.profiles.confirm = async () => 41.2

const setup = (): ReturnType<typeof useSetupStore.getState> => useSetupStore.getState()
const begin = (): void => {
  asked = []
  jobs = []
  library = []
  startsAs = { phase: 'ready' }
  status = { ...status, phase: 'stopped', pid: null, error: null }
  useDownloadStore.setState({ jobs })
  useServerStore.setState({ status, models: [], error: null })
  useServerStore.setState((s) => ({ draft: { ...s.draft, modelPath: '' } }))
  useSetupStore.setState({ pick: null, stage: 'idle', error: null, speed: null, runsOn: null })
  setup().choose({ kind: 'offer', offer })
}

console.log('the setup, from the download to a model that answers')
begin()
let run = setup().run()
await settle()
assert.equal(setup().stage, 'download')
const path = `/models/${offer.file}`
library = [model(offer.file, offer.bytes)]
job(jobs[0]!.id, { state: 'done', modelPath: path })
await settle()
assert.deepEqual([setup().stage, asked], ['download', [`download ${offer.file}`]])
ok('it waits for the file for images too')
job(jobs[1]!.id, { state: 'failed', error: 'gone' })
await run
assert.deepEqual([setup().stage, setup().error, setup().speed, setup().runsOn], ['passed', null, 41.2, null])
assert.deepEqual(asked, [`download ${offer.file}`, `start ${path}`, 'done'])
ok('which may fail: the model answers without it. With a card there is nothing to compare')

begin()
graphics = { ...graphics, shared: true, devices: [{ name: 'Radeon 780M', integrated: true }] }
library = [model(offer.file, offer.bytes)]
useServerStore.setState({ models: library })
says({ phase: 'ready', pid: 3 })
await setup().run()
assert.deepEqual(asked, ['stop', `compare ${path}`, `start ${path}`, 'done'])
assert.deepEqual([setup().stage, setup().runsOn], ['passed', 'processor'])
ok('integrated graphics are compared with the processor before the start, and a file that is here is not downloaded')

console.log('what goes wrong')
graphics = { ...graphics, shared: false }
begin()
run = setup().run()
await settle()
job(jobs[0]!.id, { state: 'failed', error: 'The disk is full.' })
await run
assert.deepEqual([setup().stage, setup().error], ['download', 'The disk is full.'])
// The one behind it has its turn, and fails too.
job(jobs[1]!.id, { state: 'failed' })
run = setup().run()
await settle()
assert.deepEqual([setup().stage, setup().error], ['download', null])
library = [model(offer.file, offer.bytes)]
job(jobs[0]!.id, { state: 'done', modelPath: path })
job(jobs[1]!.id, { state: 'done' })
await run
assert.equal(setup().stage, 'passed')
ok('a failed download says why, and can be tried again')

begin()
run = setup().run()
await settle()
await setup().cancel()
await run
assert.deepEqual(asked, [`download ${offer.file}`, 'cancel mmproj-F16.gguf', `cancel ${offer.file}`])
assert.deepEqual([setup().stage, setup().error], ['idle', null])
ok('cancelling ends both files, the waiting one first, and starts nothing')

begin()
startsAs = { phase: 'crashed', error: 'Not enough memory.' }
useServerStore.setState({ models: (library = [model(offer.file, offer.bytes)]) })
await setup().run()
assert.deepEqual([setup().stage, setup().error, asked.includes('done')], ['start', 'Not enough memory.', false])
ok('a model that does not start says why')

begin()
llama.downloads.files = async () => []
await setup().run()
assert.match(setup().error ?? '', /no longer on Hugging Face/)
ok('so does one that is gone from Hugging Face')

console.log('the computer, and the models it has')
const GIB = 1024 ** 3
const view = { due: true, processor: null, ramBytes: 16 * GIB }
assert.deepEqual(computerOf(view, false, [{ totalMiB: 2048 }, { totalMiB: 8176 }]), { cardMiB: 8176, ramMiB: 16384 })
assert.deepEqual(computerOf(view, true, [{ totalMiB: 8000 }]), { cardMiB: null, ramMiB: 16384 })
ok('memory that integrated graphics share is not counted twice')
const mine = [
  model('old.gguf', 4e9),
  model('used.gguf', 4e9, { lastUsedAt: 5 }),
  model('huge.gguf', 90e9),
  model('base.gguf', 4e9, { hasChatTemplate: false }),
  model('mmproj.gguf', 1e9, { isProjector: true }),
  model(offer.file, offer.bytes)
]
assert.deepEqual(modelsHere(mine, computer).map((one) => one.fileName), ['used.gguf', 'old.gguf'])
ok('only models that can chat, that it can hold, and that are not offered already')

console.log(`\n${n} assertions passed`)
