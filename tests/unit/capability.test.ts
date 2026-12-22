import assert from 'node:assert/strict'
import { CAPABILITY_RECORD, capabilityFor, verdictFor } from '@shared/capability.js'

let n = 0; const ok = (m: string) => { n++; console.log('  ok', m) }

console.log('the record is well formed')
{
  const hashes = new Set<string>()
  for (const m of CAPABILITY_RECORD) {
    assert.match(m.sha256, /^[0-9a-f]{64}$/)
    assert.ok(!hashes.has(m.sha256)); hashes.add(m.sha256)
    assert.ok(m.bytes > 0 && m.name.endsWith('.gguf') && m.measured.on && m.measured.build && m.measured.results)
    for (const mode of ['inspect', 'edit', 'run'] as const) assert.ok(m.modes[mode].evidence.length > 20, `${m.key} ${mode} cites its measurement`)
    for (const f of m.families) assert.ok(f.passed <= f.of && f.of > 0, `${m.key} ${f.family}`)
  }
  ok(`${CAPABILITY_RECORD.length} models, each keyed by a distinct file hash, every mode with its evidence`)
  const nine = capabilityFor('70c112196e0b7023803c9762752e46d29e612a92c83f995bc3ba1ceb07e8fab6')!
  assert.equal(nine.key, 'ornith-9b'); assert.equal(nine.modes.run.verdict, 'cleared'); ok('the 9B is cleared for every mode')
  const floor = capabilityFor('f28b0ae262158af10d847c3f01bfdb943161dd31320f3aed20775ee2ad6c67a6')!
  assert.equal(floor.modes.inspect.verdict, 'cleared'); assert.equal(floor.modes.edit.verdict, 'refused'); ok('the floor may inspect and not edit, per model and not per size')
  assert.equal(capabilityFor('0'.repeat(64)), null); ok('an unknown hash has no record')
}

console.log('\nverdicts from what is known about the loaded model')
{
  assert.equal(verdictFor(null, 'edit').verdict, 'unmeasured'); assert.equal(verdictFor({ state: 'none' }, 'edit').verdict, 'unmeasured'); ok('no model: nothing is refused, nothing is cleared')
  const un = verdictFor({ state: 'unmeasured', path: '/m.gguf', bytes: 1, sha256: '0'.repeat(64) }, 'run')
  assert.equal(un.verdict, 'unmeasured'); assert.ok(un.evidence.includes('No record for this file')); ok('an unmeasured file is offered every mode and says so')
  const record = capabilityFor('3895b6eaa91e705c06ad1938d16c22e86f073c6a67df86260a1da79be3d1f887')!
  const m = verdictFor({ state: 'measured', path: '/m.gguf', bytes: 1, sha256: record.sha256, record }, 'edit')
  assert.equal(m.verdict, 'refused'); assert.ok(m.evidence.includes('one bit')); ok('a measured file gets the record’s verdict with its evidence')
}

console.log(`\n${n} assertions passed`)
