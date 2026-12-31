import assert from 'node:assert/strict'
import {
  comparisonLine, computerTitle, launchFromShared, matching, modelTitle, profileLines, profileToShare, readList, sameGraphics, shareUrl, thisComputer,
  type Computer, type SharedProfile
} from '../../src/shared/sharedProfile.js'
import type { BinaryInfo, GpuDevice, GraphicsView, LaunchProfileView, SetupView } from '../../src/shared/types.js'

let n = 0
const ok = (m: string): void => {
  n++
  console.log('  ok', m)
}

const GIB = 1024 ** 3
const setup: SetupView = { due: false, processor: 'AMD Ryzen 7 5700X', ramBytes: 31.3 * GIB, system: 'Windows' }
const card: GpuDevice = { id: 'Vulkan0', name: 'AMD Radeon RX 6600', totalMiB: 8176, freeMiB: 7000 }
const inside: GpuDevice = { id: 'Vulkan1', name: 'AMD Radeon(TM) Graphics', totalMiB: 15000, freeMiB: 14000 }
const seen = (shared: boolean, ...devices: [string, boolean | null][]): GraphicsView => ({
  devices: devices.map(([name, integrated]) => ({ name, integrated })), shared, uses: 'graphics', test: null, testing: false
})

console.log('which computer this is')
const mine = thisComputer(setup, seen(false, [card.name, false]), [card])
assert.deepEqual(mine, { processor: 'AMD Ryzen 7 5700X', graphics: 'AMD Radeon RX 6600', graphicsGb: 8, memoryGb: 32, system: 'Windows' })
assert.deepEqual(thisComputer(setup, seen(false, [card.name, false], [inside.name, true]), [card, inside]), mine)
ok('a graphics card counts, and graphics beside it that are part of the processor do not')
const linux = thisComputer({ ...setup, system: 'Linux' }, seen(false, ['AMD Radeon RX 6600 (RADV NAVI23)', false]), [{ ...card, name: 'AMD Radeon RX 6600 (RADV NAVI23)' }])
assert.deepEqual(linux, { ...mine, system: 'Linux' })
ok('the same card has the same name on Linux')
const laptop = thisComputer(setup, seen(true, [inside.name, true]), [inside])
assert.deepEqual([laptop.graphics, laptop.graphicsGb], ['AMD Radeon Graphics', null])
// The processor was chosen: llama.cpp is then shown no devices.
assert.deepEqual(thisComputer(setup, seen(true, [inside.name, true]), []), laptop)
assert.deepEqual([thisComputer(setup, seen(false), []).graphics, thisComputer({ ...setup, processor: null }, null, []).processor], [null, null])
ok('integrated graphics have no memory of their own, and a computer can have none')
const two = thisComputer(setup, seen(false, ['NVIDIA RTX 3090', false], ['NVIDIA RTX 3090', false]), [1, 2].map((i) => ({ id: `CUDA${i}`, name: 'NVIDIA RTX 3090', totalMiB: 24576, freeMiB: 1 })))
assert.deepEqual([two.graphics, two.graphicsGb], ['NVIDIA RTX 3090 + NVIDIA RTX 3090', 48])
ok('two cards are both named, with the memory of both')

console.log('what is shared')
const launch = {
  key: 'k',
  modelPath: 'C:\\Users\\someone\\secret-folder\\Qwen3.5-9B-Q4_K_M.gguf',
  modelName: 'Someone’s own name for it',
  config: {
    autoFit: true, gpuLayers: 999, contextSize: 4096, flashAttn: true, cacheTypeK: 'q8_0', cacheTypeV: 'q8_0',
    noWarmup: false, parallel: 1, threads: -1, cpuMoeLayers: 0, mmprojPath: 'C:\\Users\\someone\\secret-folder\\mmproj.gguf', alias: 'nickname',
    extraArgs: '--mlock --api-key hunter2 --lora=C:\\Users\\someone\\a.gguf -ub -1 --hunter3 -hunter4'
  },
  lastUsedAt: 0, loadMs: null, actualContext: 47104
} as unknown as LaunchProfileView
const binary = {
  version: '0.3.0-dev (build 13499, commit 50f068fff)',
  flags: ['--mlock', '--api-key', '--lora'],
  flagDocs: [{ names: '-ub, --ubatch-size' }]
} as unknown as BinaryInfo
const about = { computer: mine, bytes: 5_680_522_464, repo: null, binary, device: card, speed: 41.238 }
const made = (patch: Partial<typeof about> = {}, config: Partial<LaunchProfileView['config']> = {}): SharedProfile => {
  const result = profileToShare({ ...launch, config: { ...launch.config, ...config } }, { ...about, ...patch })
  if ('problem' in result) throw new Error(result.problem)
  return result.profile
}
// The list's own test (giobuilds/lowerbeam-profiles, tests/profile.test.mjs) reads these lines, with other flags.
assert.equal(
  profileLines(made({}, { extraArgs: '--mlock -ub 512' })).map((line) => line.join(': ')).join('\n'),
  `Processor: AMD Ryzen 7 5700X
Graphics: AMD Radeon RX 6600
Graphics memory: 8 GB
Memory: 32 GB
System: Windows
Model: Qwen3.5-9B-Q4_K_M.gguf
Model size: 5680522464 bytes
From: unsloth/Qwen3.5-9B-GGUF
llama.cpp build: 13499
Runs on: Vulkan
GPU layers: chosen by llama.cpp
Context: 47104 tokens
KV cache: q8_0 / q8_0
Flash attention: on
Parallel chats: 1
Images read by: graphics
Speculative decoding: auto
Extra flags: --mlock -ub
Speed: 41.2 tokens a second`
)
ok('the lines are those the list reads, and the setup’s models are known by their repository')
const url = new URL(shareUrl(made()))
assert.equal(url.origin + url.pathname, 'https://github.com/giobuilds/lowerbeam-profiles/issues/new')
assert.deepEqual([...url.searchParams.keys()], ['template', 'title', 'profile'])
assert.equal(url.searchParams.get('title'), 'Qwen3.5 9B')
assert.match(url.searchParams.get('profile')!, /Extra flags: --mlock --api-key --lora -ub\n/)
for (const secret of ['hunter', 'someone', 'secret', 'mmproj', 'nickname']) assert.ok(!decodeURIComponent(url.href).toLowerCase().includes(secret), secret)
ok('no folder, no name and no value of a flag is in the address')
assert.deepEqual(
  [made({ device: null }).backend, made({}, { autoFit: false, gpuLayers: 0 }).backend, made({ device: null }).images, made({}, { mmprojPath: null }).images, made({ device: null }, { autoFit: false, gpuLayers: 20 }).gpuLayers],
  ['CPU', 'CPU', 'processor', null, 0]
)
assert.deepEqual([made({}, { autoFit: false, gpuLayers: 20, contextSize: 16384 }).gpuLayers, made({}, { autoFit: false, gpuLayers: 20, contextSize: 16384 }).context], [20, 16384])
ok('it says what the model ran on, and the settings as they were chosen')
const odd = profileToShare({ ...launch, modelPath: '/models/модель.gguf' }, about)
assert.match('problem' in odd ? odd.problem : '', /name of this model file/)
ok('a model the list has no room for is not sent')
const long = made({ computer: { ...mine, processor: 'p'.repeat(80), graphics: 'g'.repeat(80) }, repo: `${'o'.repeat(40)}/${'r'.repeat(96)}` })
assert.ok(shareUrl({ ...long, file: `${'f'.repeat(120)}.gguf` }).length < 2000)
ok('the address is one Windows opens, with long names too')

console.log('the list')
const row = made()
assert.deepEqual(readList({ schema: 1, profiles: [{ ...row, added: '2027-01-01' }, { ...row, file: '../x.gguf' }, { ...row, speed: 0 }, 'x', { ...row, system: 'Haiku' }] }), [row])
assert.deepEqual([readList(null), readList({}), readList({ profiles: 'x' })], [[], [], []])
ok('a row that says something else is left out, and the others are kept')

console.log('which of them match')
const other = (patch: Partial<SharedProfile>): SharedProfile => ({ ...row, ...patch })
const names = (list: SharedProfile[], here: Computer = mine): number[] => matching(list, here, undefined, 9).map((one) => one.speed)
const sameCard = other({ speed: 1, processor: 'Intel Core i5-12400', memoryGb: 16 })
const sameAll = other({ speed: 2 })
const like = other({ speed: 3, graphics: 'NVIDIA GeForce RTX 3050', processor: 'AMD Ryzen 7 5700X' })
const models = (list: SharedProfile[]): SharedProfile[] => list.map((one, i) => ({ ...one, file: `m${i}.gguf` }))
assert.deepEqual(names(models([like, sameCard, sameAll])), [2, 1, 3])
ok('the same card goes first, then the same processor')
assert.deepEqual(names([other({ speed: 5 }), like, other({ speed: 6 })]), [6])
ok('each model is there once, from the closest computer and the latest measurement')
const big = { bytes: 20 * GIB, cpuMoeLayers: -1 }
assert.deepEqual(names(models([other({ graphicsGb: 12, speed: 1 }), other({ graphicsGb: 6, speed: 2 }), other({ graphicsGb: 3, speed: 3 }), other({ ...big, memoryGb: 64, speed: 4 }), other({ ...big, memoryGb: 32, speed: 5 }), other({ memoryGb: 64, speed: 6 })])), [5, 2, 6])
ok('one that needs more than there is here is left out, and one for a far smaller card')
const cpu = other({ backend: 'CPU', speed: 1 })
const apu = other({ graphics: 'AMD Radeon Graphics', graphicsGb: null, speed: 2 })
assert.deepEqual([names(models([cpu, apu])), names(models([cpu, apu, row]), laptop), names(models([cpu, apu, row]), { ...laptop, graphics: null })], [[], [2, 1], [1]])
ok('without a graphics card it is the ones that ran without one')
assert.deepEqual(names([other({ repo: null })]), [])
assert.equal(matching([other({ repo: null })], mine, { fileName: row.file, fileSize: row.bytes }).length, 1)
assert.equal(matching([row], mine, { fileName: row.file, fileSize: 5 }).length, 0)
ok('one to download says where from, and for a model that is here it is the very same file')

console.log('how it is shown and used')
assert.equal(computerTitle(row), 'Ryzen 7 5700X · RX 6600 8 GB · 32 GB')
assert.equal(computerTitle({ ...row, processor: '11th Gen Intel Core i5-1135G7', graphics: null, graphicsGb: null }), 'Core i5-1135G7 · 32 GB')
assert.deepEqual([modelTitle(row.file), modelTitle('Some-7B-Q4_0.gguf')], ['Qwen3.5 9B', 'Some-7B-Q4_0'])
assert.deepEqual([sameGraphics(row, mine), sameGraphics(like, mine), sameGraphics({ ...row, graphics: null }, { ...mine, graphics: null })], [true, false, false])
ok('a computer and a model have the short names people use')
const fit = launchFromShared(row, '/m.gguf', '/p.gguf')
assert.deepEqual([fit.modelPath, fit.mmprojPath, fit.autoFit, fit.contextSize, fit.cacheTypeK, fit.parallel, fit.extraArgs], ['/m.gguf', '/p.gguf', true, 4096, 'q8_0', 1, ''])
const set = launchFromShared({ ...row, gpuLayers: 20, context: 16384, images: 'processor', speculative: 'draft' }, '/m.gguf', null)
assert.deepEqual([set.autoFit, set.gpuLayers, set.contextSize, set.mmprojOffload, set.speculative], [false, 20, 16384, false, 'auto'])
ok('the settings go into the launch, and extra flags do not')
assert.equal(comparisonLine(41.2, 9.04), 'The shared profile says 41 tokens a second. This computer got 9.')
ok('the two speeds are compared in a sentence')

console.log(`\n${n} assertions passed`)
