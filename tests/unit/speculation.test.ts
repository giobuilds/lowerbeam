import assert from 'node:assert/strict'
import { canDraftFor } from '@shared/speculation.js'

let n = 0; const ok = (m: string) => { n++; console.log('  ok', m) }

console.log('which models can draft for which')
{
  const qwen = { vocabSize: 248320, tokenizerModel: 'gpt2', tokenizerPre: 'qwen35' }
  assert.equal(canDraftFor({ ...qwen }, qwen), null); ok('the same tokenizer: yes')
  assert.match(canDraftFor({ ...qwen, vocabSize: 49152 }, qwen)!, /49,152 tokens/); ok('another vocabulary: no, and says why')
  assert.match(canDraftFor({ ...qwen, tokenizerPre: 'llama-bpe' }, qwen)!, /splits text differently/); ok('the same size but another pre-tokenizer: no')
}

console.log(`\n${n} assertions passed`)
