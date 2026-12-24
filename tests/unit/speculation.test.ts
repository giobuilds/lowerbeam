import assert from 'node:assert/strict'
import {
  canDraftFor,
  CONTEXT_FLOOR,
  refusesForContextShrink,
  resolveSpeculation,
  taskForCodingMode
} from '@shared/speculation.js'

let n = 0; const ok = (m: string) => { n++; console.log('  ok', m) }

console.log('which models can draft for which')
{
  const qwen = { vocabSize: 248320, tokenizerModel: 'gpt2', tokenizerPre: 'qwen35' }
  assert.equal(canDraftFor({ ...qwen }, qwen), null); ok('the same tokenizer: yes')
  assert.match(canDraftFor({ ...qwen, vocabSize: 49152 }, qwen)!, /49,152 tokens/); ok('another vocabulary: no, and says why')
  assert.match(canDraftFor({ ...qwen, tokenizerPre: 'llama-bpe' }, qwen)!, /splits text differently/); ok('the same size but another pre-tokenizer: no')
}

console.log('\ntask-aware auto speculation')
{
  assert.equal(taskForCodingMode('edit'), 'coding-edit')
  assert.equal(taskForCodingMode('run'), 'coding-edit')
  assert.equal(taskForCodingMode('inspect'), 'chat')
  ok('edit and run are coding-edit tasks; inspect is not')

  const coding = resolveSpeculation({ task: 'coding-edit' })
  assert.equal(coding.mode, 'ngram')
  ok('auto enables n-gram lookup for a coding edit')

  const chat = resolveSpeculation({ task: 'chat' })
  assert.equal(chat.mode, 'off')
  ok('auto keeps speculation off for prose chat')

  const absent = resolveSpeculation({ task: 'coding-edit', setting: null })
  assert.equal(absent.mode, 'ngram')
  const auto = resolveSpeculation({ task: 'chat', setting: 'auto' })
  assert.equal(auto.mode, 'off')
  ok('a missing setting and Auto both follow the task')
}

console.log('\nexplicit user override')
{
  assert.equal(resolveSpeculation({ task: 'chat', setting: 'ngram' }).mode, 'ngram')
  ok('an explicit n-gram choice stays on for chat')

  assert.equal(resolveSpeculation({ task: 'coding-edit', setting: 'off' }).mode, 'off')
  ok('an explicit Off stays off for a coding edit')

  assert.equal(resolveSpeculation({ task: 'chat', setting: 'mtp' }).mode, 'mtp')
  assert.equal(resolveSpeculation({ task: 'coding-edit', setting: 'draft' }).mode, 'draft')
  ok('MTP and a draft model stay as chosen, whatever the task')

  const shrunk = resolveSpeculation({
    task: 'chat',
    setting: 'ngram',
    contextWithout: 20480,
    contextWith: 8192
  })
  assert.equal(shrunk.mode, 'ngram')
  ok('an explicit choice is kept even when speculation would shrink the context')
}

console.log('\nmeasurement opt-in')
{
  const proseWin = {
    mode: 'ngram' as const,
    without: { code: 20, prose: 18 },
    with: { code: 34, prose: 19 }
  }
  assert.equal(resolveSpeculation({ task: 'chat', measurement: proseWin }).mode, 'ngram')
  ok('chat opts in when a measurement showed prose no slower')

  const proseLoss = {
    mode: 'mtp' as const,
    without: { code: 36, prose: 36 },
    with: { code: 48, prose: 25 }
  }
  assert.equal(resolveSpeculation({ task: 'chat', measurement: proseLoss }).mode, 'off')
  ok('chat stays off when a measurement showed prose slower')

  assert.equal(resolveSpeculation({ task: 'coding-edit', measurement: proseLoss }).mode, 'mtp')
  ok('a coding edit uses the measured kind when the rewrite was faster')

  const codeLoss = {
    mode: 'ngram' as const,
    without: { code: 30, prose: 20 },
    with: { code: 22, prose: 20 }
  }
  assert.equal(resolveSpeculation({ task: 'coding-edit', measurement: codeLoss }).mode, 'ngram')
  ok('a coding edit still uses n-gram when the rewrite was not faster')
}

console.log('\ncontext-shrink guard')
{
  assert.equal(refusesForContextShrink(20480, 12288), true)
  assert.equal(refusesForContextShrink(20480, CONTEXT_FLOOR), false)
  assert.equal(refusesForContextShrink(8192, 4096), true)
  assert.equal(refusesForContextShrink(8192, 8192), false)
  assert.equal(refusesForContextShrink(null, 8192), false)
  ok('the guard fires when speculation shrinks the fitted context below the floor')

  const refused = resolveSpeculation({
    task: 'coding-edit',
    contextWithout: 20480,
    contextWith: 8192
  })
  assert.equal(refused.mode, 'off')
  assert.match(refused.reason, /shrink/)
  ok('auto n-gram is refused when it would shrink the fitted context below the floor')

  const kept = resolveSpeculation({
    task: 'coding-edit',
    contextWithout: 32768,
    contextWith: 24576
  })
  assert.equal(kept.mode, 'ngram')
  ok('auto n-gram stays on when the fitted context remains above the floor')
}

console.log(`\n${n} assertions passed`)
