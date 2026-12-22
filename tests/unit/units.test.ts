import assert from 'node:assert/strict'
import { DEFAULT_LAUNCH_CONFIG } from '@shared/types.js'
import { launchConfigSchema } from '@shared/schema.js'

let pass = 0
const t = (name: string, fn: () => void) => { fn(); pass++; console.log('  ok', name) }

const cfg = { modelPath: '/models/m.gguf', ...DEFAULT_LAUNCH_CONFIG, alias: 'test', extraArgs: '--mlock --no-mmap' }

console.log('schema rejects hostile input')
t('rejects path traversal-free but empty model', () => {
  assert.throws(() => launchConfigSchema.parse({ ...cfg, modelPath: '' }))
})
t('rejects non-integer gpuLayers', () => {
  assert.throws(() => launchConfigSchema.parse({ ...cfg, gpuLayers: 1.5 }))
})
t('rejects unknown cache type', () => {
  assert.throws(() => launchConfigSchema.parse({ ...cfg, cacheTypeK: 'q3_k' }))
})

console.log(`\n${pass} assertions passed`)
