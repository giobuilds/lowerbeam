import assert from 'node:assert/strict'
import { recommendedQuant } from '../../src/shared/moeFit.js'

let n = 0
const ok = (m: string) => {
  n++
  console.log('  ok', m)
}

console.log('which quant to recommend')
{
  const file = (name: string, size: number) => ({ path: name, size, isProjector: false, isDraft: false })
  const files = [
    file('Qwen3.8-35B-A3B-IQ2_M.gguf', 12),
    file('Qwen3.8-35B-A3B-Q3_K_M.gguf', 16),
    file('Qwen3.8-35B-A3B-Q4_K_M.gguf', 20),
    file('Qwen3.8-35B-A3B-Q8_0.gguf', 40),
    file('mmproj-Qwen3.8.gguf', 1),
    file('Qwen3.8-35B-A3B-Q4_K_M-mtp.gguf', 1)
  ]
  const hybrid = Object.fromEntries(files.map((f) => [f.path, { verdict: 'hybrid' }]))
  hybrid['mmproj-Qwen3.8.gguf'] = { verdict: 'full' }
  files[4]!.isProjector = true
  files[5]!.isDraft = true

  assert.equal(recommendedQuant(files, hybrid, 8192), 'Qwen3.8-35B-A3B-IQ2_M.gguf')
  assert.equal(recommendedQuant(files, hybrid, 7344), 'Qwen3.8-35B-A3B-IQ2_M.gguf')
  assert.equal(recommendedQuant(files, hybrid, 12288), 'Qwen3.8-35B-A3B-Q4_K_M.gguf')
  assert.equal(recommendedQuant(files, hybrid, 6000), null)
  const noIq2 = files.filter((f) => !f.path.includes('IQ2'))
  assert.equal(recommendedQuant(noIq2, hybrid, 8192), 'Qwen3.8-35B-A3B-Q3_K_M.gguf')
  const onlyQ8 = { 'Qwen3.8-35B-A3B-Q8_0.gguf': { verdict: 'hybrid' } }
  assert.equal(recommendedQuant(files, onlyQ8, 12288), null)
  const withFull = { ...hybrid, 'Qwen3.8-35B-A3B-Q3_K_M.gguf': { verdict: 'full' }, 'Qwen3.8-35B-A3B-Q4_K_M.gguf': { verdict: 'full' } }
  assert.equal(recommendedQuant(files, withFull, 8192), 'Qwen3.8-35B-A3B-Q4_K_M.gguf')
  ok('8 GB prefers IQ2_M then Q3, 12 GB prefers Q4_K_M, and a full-VRAM quant still wins')
}

console.log(`\n${n} assertions passed`)
