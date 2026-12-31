import assert from 'node:assert/strict'
import { testSentence } from '../../src/shared/runsOn.js'

const test = { model: 'qwen.gguf', llama: '1.2.0 (build 13368)', at: 0 }

console.log('what the test of the graphics found')
assert.equal(
  testSentence({ ...test, graphics: { prompt: 41, generation: 5.24 }, processor: { prompt: 40, generation: 11.6 } }),
  'With qwen.gguf: graphics 5.2 tokens a second, processor 12 tokens a second.'
)
console.log('  ok both speeds, a small one with a decimal')
assert.equal(
  testSentence({ ...test, graphics: null, processor: { prompt: 40, generation: 11 } }),
  'With qwen.gguf: graphics could not run it, processor 11 tokens a second.'
)
console.log('  ok one that could not run the model')
console.log('\n2 assertions passed')
