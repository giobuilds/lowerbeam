import assert from 'node:assert/strict'
import type { FitVerdict } from '../../src/shared/types.js'
import { recommendedQuant, standsFor } from '../../src/shared/moeFit.js'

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

console.log('which size stands for a model in a list')
{
  const files = [
    { path: 'imatrix.gguf', size: 1 },
    { path: 'mmproj-m.gguf', size: 2, isProjector: true },
    { path: 'm-IQ2_M.gguf', size: 30 },
    { path: 'm-Q4_K_M.gguf', size: 50 },
    { path: 'm-Q8_0.gguf', size: 90 },
    { path: 'm-Q8_0-mtp.gguf', size: 3, isDraft: true }
  ]
  const all = (...verdicts: FitVerdict[]) => Object.fromEntries(['m-IQ2_M.gguf', 'm-Q4_K_M.gguf', 'm-Q8_0.gguf'].map((path, i) => [path, { verdict: verdicts[i] ?? verdicts[0]! }]))
  const pick = (fits: Record<string, { verdict: FitVerdict }>, card: number | null = 8192) => standsFor(files, fits, card)
  assert.equal(pick(all('full', 'full', 'partial')), 'm-Q4_K_M.gguf')
  assert.equal(pick(all('hybrid')), 'm-IQ2_M.gguf')
  ok('the one to download')
  assert.equal(pick(all('memory'), null), 'm-Q4_K_M.gguf')
  ok('Q4 where the processor does the work, however much would fit')
  assert.equal(pick(all('partial')), 'm-IQ2_M.gguf')
  assert.equal(pick(all('cpu')), 'm-IQ2_M.gguf')
  assert.equal(pick(all('partial', 'hybrid', 'cpu'), 6000), 'm-Q4_K_M.gguf')
  ok('the smallest of those that suit this computer best, when there is none to recommend')
  assert.equal(pick(all('unknown'), null), 'm-Q4_K_M.gguf')
  assert.equal(pick({ 'imatrix.gguf': { verdict: 'unknown' } }), 'imatrix.gguf')
  assert.equal(pick({}), null)
  assert.equal(pick({ 'm-Q8_0-mtp.gguf': { verdict: 'full' } }), null)
  ok('the usual size when nothing is known, and never a part of a model')
}

console.log(`\n${n} assertions passed`)
