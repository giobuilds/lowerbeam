import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { measurementUrl } from '../../src/shared/measurement.ts'
import type { BinaryInfo, GpuDevice, LaunchProfileView } from '../../src/shared/types.ts'

const profile = {
  key: 'k',
  modelPath: '/home/someone/secret-folder/Gemma-4-E4B-Q4_K_M.gguf',
  modelName: 'Gemma-4-E4B-Q4_K_M.gguf',
  config: {
    autoFit: true, gpuLayers: 99, contextSize: 0, flashAttn: true, cacheTypeK: 'q8_0', cacheTypeV: 'q8_0',
    noWarmup: false, parallel: 1, threads: -1, cpuMoeLayers: 0, mmprojPath: '/home/someone/secret-folder/mmproj.gguf',
    extraArgs: '--api-key hunter2 --lora=/home/someone/secret-folder/a.gguf --top-k -1'
  },
  lastUsedAt: 0, loadMs: null, actualContext: 47104
} as unknown as LaunchProfileView
const binary = { version: '0.3.0-dev (build 13499, commit 50f068fff)' } as BinaryInfo
const device: GpuDevice = { id: 'Vulkan0', name: 'AMD Radeon RX 6600', totalMiB: 8176, freeMiB: 7000 }

const url = new URL(measurementUrl(profile, 38.27, { version: '0.21.0', binary, device }))
const field = (id: string): string | null => url.searchParams.get(id)
assert.equal(url.origin + url.pathname, 'https://github.com/giobuilds/lowerbeam/issues/new')
assert.equal(field('model'), 'Gemma-4-E4B-Q4_K_M')
assert.equal(field('gpu'), 'AMD Radeon RX 6600, 8 GB')
assert.equal(field('llamacpp'), '0.3.0-dev (build 13499, commit 50f068fff), Vulkan')
assert.equal(field('context'), '47104')
assert.equal(field('speed'), 'tg 38.3 t/s')
assert.match(field('settings')!, /KV cache: q8_0 \/ q8_0/)
console.log('ok a measurement fills the form in')

assert.match(field('settings')!, /Extra flags: --api-key --lora --top-k$/)
for (const secret of ['hunter2', 'someone', 'secret-folder', 'mmproj']) assert.ok(!decodeURIComponent(url.href).includes(secret), secret)
console.log('ok no folder and no flag value is in it')

const template = readFileSync(new URL(`../../.github/ISSUE_TEMPLATE/${field('template')}`, import.meta.url), 'utf8')
const ids = [...template.matchAll(/^ {4}id: (\w+)$/gm)].map((m) => m[1])
for (const id of url.searchParams.keys()) assert.ok(['template', 'title', ...ids].includes(id), `${id} is not a field of the form`)
console.log('ok every field is one the form has')

const bare = new URL(measurementUrl(profile, null, { version: '0.21.0', binary: null, device: null }))
assert.equal(bare.searchParams.has('speed'), false)
assert.equal(bare.searchParams.get('gpu'), 'CPU only')
console.log('ok a speed that was not measured is left for the person')
