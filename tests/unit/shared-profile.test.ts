import assert from 'node:assert/strict'
import type { LaunchConfig } from '@shared/types.js'
import { DEFAULT_LAUNCH_CONFIG } from '@shared/types.js'
import {
  CATALOG_INDEX_URL,
  catalogFileUrl,
  catalogUrlAllowed,
  comparisonLine,
  describeLaunch,
  draftFromOffer,
  matchBackend,
  matchShared,
  matchVram,
  measurementIssueUrl,
  sharedOffer,
  sharedProfileSchema,
  shouldHashModel,
  urlHidesPath,
  type MatchMachine,
  type MatchModel,
  type SharedProfile
} from '@shared/sharedProfile.js'

let n = 0
const ok = (message: string, fn?: () => void): void => {
  fn?.()
  n++
  console.log('  ok', message)
}

const SHA = 'ab'.repeat(32)
const OTHER = 'cd'.repeat(32)

function row(patch: {
  gpu?: Partial<SharedProfile['gpu']>
  model?: Partial<SharedProfile['model']>
  llamacpp?: Partial<SharedProfile['llamacpp']>
  launch?: Partial<SharedProfile['launch']>
  measured?: Partial<SharedProfile['measured']>
} = {}): SharedProfile {
  const base: SharedProfile = {
    schema: 1,
    gpu: {
      vendorId: '0x1002',
      deviceId: '0x73ff',
      name: 'AMD Radeon RX 6600',
      vramMiB: 8176,
      backend: 'vulkan',
      driver: 'RADV Mesa 25.2'
    },
    model: {
      sha256: SHA,
      file: 'model.gguf',
      arch: 'qwen2',
      paramsB: 9,
      quant: 'Q4_K_M',
      bytes: 1000
    },
    llamacpp: { build: 10826, minBuild: 10800 },
    launch: {
      fit: true,
      ctx: null,
      gpuLayers: null,
      parallel: 1,
      kvType: 'f16',
      flashAttn: 'on',
      mmproj: 'cpu',
      spec: 'off'
    },
    measured: {
      genTokPerSec: 36.5,
      promptTokPerSec: null,
      peakVramMiB: 7140,
      contextGot: 11776,
      on: '2026-10-10',
      runs: 1
    },
    source: { kind: 'maintainer', ref: '#169', reports: 1, days: 1 }
  }
  const merged = {
    ...base,
    ...patch,
    gpu: { ...base.gpu, ...patch.gpu },
    model: { ...base.model, ...patch.model },
    llamacpp: { ...base.llamacpp, ...patch.llamacpp },
    launch: { ...base.launch, ...patch.launch },
    measured: { ...base.measured, ...patch.measured },
    source: base.source
  }
  const parsed = sharedProfileSchema.safeParse(merged)
  if (!parsed.success) throw new Error(parsed.error.message)
  return parsed.data
}

const machine: MatchMachine = {
  vendorId: '0x1002',
  deviceId: '0x73ff',
  vramMiB: 8176,
  backend: 'vulkan',
  build: 10826,
  driver: 'RADV Mesa 25.2'
}
const model: MatchModel = { sha256: SHA, arch: 'qwen2', quant: 'Q4_K_M', paramsB: 9 }

console.log('matching')
{
  const loose = row({
    gpu: { deviceId: '0x1111', vramMiB: 8192 },
    model: { sha256: OTHER },
    measured: { genTokPerSec: 1 }
  })
  const exactLate = row({ measured: { genTokPerSec: 99 } })
  const exactFirst = row({ measured: { genTokPerSec: 10 } })
  const hit = matchShared([loose, exactFirst, exactLate], machine, model)
  assert.equal(hit?.kind, 'exact')
  assert.equal(hit?.profile.measured.genTokPerSec, 10)
  ok('exact wins over an earlier loose row, and the first exact row wins a tie')

  const close = matchShared(
    [row({ gpu: { deviceId: '0x2222', vramMiB: 8176 + 256 } })],
    machine,
    model
  )
  assert.equal(close?.kind, 'close')
  assert.match(close?.driverNote ?? '', /^$/)
  assert.equal(close?.buildWarning, null)
  ok('same model within 256 MiB, on a different card, is a close match')

  const tooFar = matchShared(
    [row({ gpu: { deviceId: '0x2222', vramMiB: 8176 + 257 }, model: { arch: 'other' } })],
    machine,
    model
  )
  assert.equal(tooFar, null)
  ok('257 MiB away is not a close match')

  const suggested = matchShared(
    [row({ gpu: { deviceId: '0x2222', vramMiB: 8176 + 257 }, model: { sha256: OTHER } })],
    machine,
    model
  )
  assert.equal(suggested?.kind, 'loose')
  assert.equal(draftFromOffer(sharedOffer(false, suggested), '/m.gguf', null), null)
  ok('same bucket, arch, quant and size is a suggestion and is not applied')

  assert.equal(
    matchShared([row({ model: { sha256: OTHER, paramsB: 12 } })], machine, model),
    null
  )
  ok('a parameter size more than about 10% off is not a loose match')

  assert.equal(matchShared([row()], { ...machine, backend: null }, model), null)
  ok('CUDA or ROCm is not a catalog backend, so nothing matches')

  assert.equal(sharedOffer(true, matchShared([row()], machine, model)), null)
  ok('a measurement already on this machine hides the shared row')

  const farBuild = matchShared([row()], { ...machine, build: 10826 + 501 }, model)
  assert.equal(farBuild?.kind, 'exact')
  assert.match(farBuild?.buildWarning ?? '', /10826/)
  assert.match(farBuild?.buildWarning ?? '', /11327/)
  assert.equal(matchShared([row()], { ...machine, build: 10826 + 500 }, model)?.buildWarning, null)
  ok('a build more than 500 away is still applied, with a warning')

  const older = matchShared(
    [row({ llamacpp: { build: 10900, minBuild: 11000 } })],
    { ...machine, build: 10900 },
    model
  )
  assert.match(older?.buildWarning ?? '', /11000/)
  ok('a machine below the profile’s minimum build is warned')

  const noted = matchShared([row()], { ...machine, driver: 'amdgpu 24.1' }, model)
  assert.match(noted?.driverNote ?? '', /25\.2/)
  assert.match(noted?.driverNote ?? '', /24\.1/)
  assert.equal(matchShared([row()], { ...machine, driver: 'Mesa 25.9' }, model)?.driverNote, null)
  ok('a different driver major is shown and does not block')
}

console.log('\nlaunch and the issue form')
{
  const fitted = draftFromOffer(
    sharedOffer(false, matchShared([row({ launch: { gpuLayers: 20, ctx: 8192 } })], machine, model)),
    '/models/m.gguf',
    '/models/mmproj.gguf'
  )
  assert.equal(fitted?.autoFit, true)
  assert.equal(fitted?.gpuLayers, DEFAULT_LAUNCH_CONFIG.gpuLayers)
  assert.equal(fitted?.contextSize, DEFAULT_LAUNCH_CONFIG.contextSize)
  assert.equal(fitted?.parallel, 1)
  assert.equal(fitted?.cacheTypeK, 'f16')
  assert.equal(fitted?.cacheTypeV, 'f16')
  assert.equal(fitted?.mmprojOffload, false)
  assert.equal(fitted?.mmprojPath, '/models/mmproj.gguf')
  ok('a fit profile does not pin context or GPU layers, and a CPU projector stays off the GPU')

  const pinned = launchOf(row({ launch: { fit: false, ctx: 8192, gpuLayers: 20, parallel: 2, kvType: 'q8_0', flashAttn: 'off', mmproj: 'off', spec: 'draft' } }))
  assert.equal(pinned.autoFit, false)
  assert.equal(pinned.contextSize, 8192)
  assert.equal(pinned.gpuLayers, 20)
  assert.equal(pinned.parallel, 2)
  assert.equal(pinned.cacheTypeK, 'q8_0')
  assert.equal(pinned.cacheTypeV, 'q8_0')
  assert.equal(pinned.flashAttn, false)
  assert.equal(pinned.speculative, 'draft')
  assert.equal(pinned.mmprojPath, null)
  ok('a profile that is not fit writes the context, layers, cache, attention and speculative mode')

  const settings = describeLaunch({ ...pinned, mmprojPath: '/secret/mmproj.gguf', mmprojOffload: true })
  assert.ok(!settings.includes('secret'))
  assert.match(settings, /projector on GPU/)
  ok('the form describes the projector without its path')

  const url = measurementIssueUrl({
    version: 'v'.repeat(600),
    gpu: 'AMD Radeon RX 6600, 8176 MiB, 0x1002:0x73ff',
    llamacpp: 'build 10826 (Vulkan)',
    model: 'model.gguf Q4_K_M',
    context: '11776',
    settings,
    speed: '34 tok/s generation',
    vram: '',
    notes: 'Measured inside Lowerbeam.'
  })
  const parsed = new URL(url)
  assert.equal(parsed.origin + parsed.pathname, 'https://github.com/giobuilds/lowerbeam/issues/new')
  assert.equal(parsed.searchParams.get('template'), 'measurement.yml')
  assert.equal(parsed.searchParams.get('version')?.length, 500)
  assert.equal(urlHidesPath(url, '/home/keeper/models/model.gguf'), true)
  assert.equal(urlHidesPath(`${url}&x=/home/keeper/models`, '/home/keeper/models/model.gguf'), false)
  assert.equal(comparisonLine(36.5, 34), 'Shared profile says 36.5 tok/s. This machine got 34.')
  ok('the issue form is pre-filled, clipped, and does not carry the model’s directory')

  assert.equal(shouldHashModel([row()], 'model.gguf', 1000), true)
  assert.equal(shouldHashModel([row()], 'model.gguf', 1001), false)
  assert.equal(shouldHashModel([row()], 'other.gguf', 1000), false)
  ok('a model file is hashed only when a row names that file and that size')
}

function launchOf(profile: SharedProfile): LaunchConfig {
  const launch = draftFromOffer(sharedOffer(false, matchShared([profile], machine, model)), '/models/m.gguf', '/models/mmproj.gguf')
  if (!launch) throw new Error('expected a launch')
  return launch
}

console.log('\nthis machine')
{
  assert.equal(matchBackend({ managedBackend: 'vulkan', deviceIds: ['ROCm0'] }), 'vulkan')
  assert.equal(matchBackend({ managedBackend: null, deviceIds: ['Vulkan0'] }), 'vulkan')
  assert.equal(matchBackend({ managedBackend: null, deviceIds: ['ROCm0'] }), null)
  assert.equal(matchBackend({ managedBackend: null, deviceIds: [] }), 'cpu')
  assert.equal(matchVram(8176, 8000), 8176)
  assert.equal(matchVram(null, 8000), 8000)
  assert.equal(matchVram(null, null), 0)
  ok('vulkan, cpu and a managed build are the backends a profile can name')

}

console.log(`\n${n} assertions passed`)
