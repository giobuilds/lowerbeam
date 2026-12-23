import assert from 'node:assert/strict'
import { modelStem, nextQuantUp, repoOf } from '../../src/shared/nextQuant.js'

let n = 0
const ok = (m: string) => {
  n++
  console.log('  ok', m)
}

const GiB = 1024 * 1024 * 1024
const file = (path: string, gib: number, extra: Record<string, boolean> = {}) => ({ path, size: gib * GiB, ...extra })

console.log('the next quant up')
{
  assert.equal(modelStem('/m/Qwen3.8-9B-Q4_K_M.gguf'), modelStem('Qwen3.8-9B-Q6_K.gguf'))
  assert.equal(modelStem('Qwen3.8-9B-UD-Q4_K_XL.gguf'), modelStem('Qwen3.8-9B-Q5_K_M.gguf'))
  assert.notEqual(modelStem('Qwen3.8-9B-Q4_K_M.gguf'), modelStem('Qwen3.8-14B-Q4_K_M.gguf'))
  assert.equal(modelStem('model.gguf'), null)
  ok('quants of one model share a stem; another size or a file with no quant does not')
}
{
  const current = file('/models/Qwen3.8-9B-Q4_K_M.gguf', 5.5)
  const files = [
    current,
    file('/models/Qwen3.8-9B-Q4_K_S.gguf', 5.6),
    file('/models/Qwen3.8-9B-Q5_K_M.gguf', 6.5),
    file('/models/Qwen3.8-9B-Q6_K.gguf', 7.4),
    file('/models/Qwen3.8-9B-Q8_0.gguf', 9.5),
    file('/models/Qwen3.8-9B-BF16.gguf', 17.9),
    file('/models/Qwen3.8-14B-Q5_K_M.gguf', 6.0),
    file('/models/mmproj-Qwen3.8-9B-Q8_0.gguf', 6.0, { isProjector: true })
  ]
  const step = nextQuantUp(current, files, 3 * 1024)
  assert.equal(step?.quant, 'Q5_K_M')
  assert.equal(Math.round(step!.extraMiB), 1024)
  assert.equal(Math.round(step!.slower * 100), 15)
  assert.equal(nextQuantUp(current, files, 1.9 * 1024), null, 'one GiB more and the margin need 2 GiB free')
  assert.equal(nextQuantUp(file('/models/Qwen3.8-9B-Q8_0.gguf', 9.5), files, 40 * 1024), null, 'full precision is not offered')
  ok('the smallest real step up that fits with the margin left, never another model, a projector or BF16')
}
{
  const jobs = [{ repo: 'unsloth/Qwen3.8-9B-GGUF', modelPath: '/dl/Qwen3.8-9B-Q4_K_M.gguf' }]
  assert.equal(repoOf('/dl/Qwen3.8-9B-Q4_K_M.gguf', jobs), 'unsloth/Qwen3.8-9B-GGUF')
  assert.equal(repoOf('/home/u/.cache/huggingface/hub/models--bartowski--Qwen3.8-9B-GGUF/snapshots/abc/Qwen3.8-9B-Q4_K_M.gguf', []), 'bartowski/Qwen3.8-9B-GGUF')
  assert.equal(repoOf('/elsewhere/Qwen3.8-9B-Q4_K_M.gguf', jobs), null)
  ok('the repo comes from the download that wrote the file or the hub cache folder')
}

console.log(`\n${n} assertions passed`)
