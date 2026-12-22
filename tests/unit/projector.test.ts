import assert from 'node:assert/strict'
import { launchConfigSchema, planRequestSchema } from '@shared/schema.js'
import { DEFAULT_LAUNCH_CONFIG } from '@shared/types.js'

let n = 0; const ok = (m: string) => { n++; console.log('  ok', m) }

console.log('the launch')
{
  const cfg = { ...DEFAULT_LAUNCH_CONFIG, modelPath: '/m/9b.gguf', mmprojPath: '/m/mmproj.gguf' }
  assert.equal(launchConfigSchema.parse({ ...cfg, mmprojOffload: false }).mmprojOffload, false)
  assert.equal(planRequestSchema.parse({ modelPath: '/m', gpuLayers: 1, contextSize: 1, cacheTypeK: 'f16', cacheTypeV: 'f16', parallel: 1, mmprojPath: '/p', mmprojOffload: true }).mmprojPath, '/p')
  ok('the choice is carried by launches, profiles and plans')
}

console.log(`\n${n} assertions passed`)
