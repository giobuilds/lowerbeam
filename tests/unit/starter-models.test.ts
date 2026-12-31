import assert from 'node:assert/strict'
import { alreadyHere, canHold, gigabytes, installedGb, starters, type Computer } from '../../src/shared/starterModels.js'

let n = 0
const ok = (m: string): void => {
  n++
  console.log('  ok', m)
}

console.log('which models the setup offers')
const offered = (cardGb: number | null, ramGb: number): string[] =>
  // Systems report a little less than what is installed.
  starters({ cardMiB: cardGb === null ? null : cardGb * 1024 - 16, ramMiB: ramGb * 1024 - 100 }).map((offer) => `${offer.name}: ${offer.why}`)

assert.deepEqual(offered(8, 32), ['Qwen3.5 9B: Recommended', 'Gemma 4 E4B: Faster replies', 'Qwen3-Coder 30B-A3B: Made for coding'])
ok('a card of 8 GB gets the three the design names')
assert.deepEqual(offered(4, 8), ['Qwen3.5 4B: Recommended', 'Gemma 4 E2B: Faster replies'])
ok('a smaller card gets a smaller model')
assert.deepEqual(offered(null, 16), ['Qwen3.5 4B: Recommended', 'Qwen3.5 2B: Faster replies'])
ok('without a card, one the processor answers with at a fair speed')
assert.deepEqual(offered(2, 8), ['Qwen3.5 2B: Recommended', 'Qwen3.5 4B: Better answers, slower'])
ok('a card too small for a model counts as none')
assert.deepEqual(offered(null, 4), ['Qwen3.5 2B: Recommended'])
ok('a computer with little memory gets only the smallest')

const coder = (cardGb: number | null, ramGb: number): string | undefined =>
  starters({ cardMiB: cardGb === null ? null : cardGb * 1024, ramMiB: ramGb * 1024 }).find((offer) => offer.why === 'Made for coding')?.file
assert.match(coder(8, 32) ?? '', /IQ2_M/)
assert.match(coder(12, 32) ?? '', /Q4_K_M/)
assert.match(coder(12, 12) ?? 'none', /none/)
assert.match(coder(null, 32) ?? '', /Q4_K_M/)
ok('the coding model comes in the quant for the card, and only with the memory for it')

for (const cardMiB of [null, 2000, 4096, 6144, 8176, 12288, 16384, 24576]) {
  for (const ramMiB of [3900, 7900, 15900, 31900, 65000]) {
    const computer: Computer = { cardMiB, ramMiB }
    const offers = starters(computer)
    assert.ok(offers.length > 0 && offers.length < 4 && new Set(offers.map((offer) => offer.file)).size === offers.length, JSON.stringify(computer))
    assert.ok(offers.every((offer) => ramMiB < 4096 || canHold(offer.bytes, computer)), JSON.stringify(computer))
  }
}
ok('every computer gets one to three, each once, and none it cannot hold')

console.log('what is already here')
const [nine] = starters({ cardMiB: 8192, ramMiB: 16384 })
assert.ok(nine)
const mine = { fileName: nine.file, fileSize: nine.bytes, path: '/lm-studio/9b.gguf' }
assert.equal(alreadyHere(nine, [{ ...mine, fileSize: 12 }, mine])?.path, mine.path)
assert.equal(alreadyHere(nine, [{ ...mine, fileSize: 12 }]), undefined)
ok('the same file, whole, is not downloaded again')

assert.deepEqual([gigabytes(5_680_522_464), gigabytes(18_556_689_568), gigabytes(668_227_264), gigabytes(980_000_000)], ['5.7 GB', '19 GB', '668 MB', '1.0 GB'])
assert.deepEqual([installedGb(31_900), installedGb(8088), installedGb(16_384)], ['32 GB', '8 GB', '16 GB'])
ok('sizes in words')

console.log(`\n${n} assertions passed`)
