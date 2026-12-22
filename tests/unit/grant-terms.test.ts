import assert from 'node:assert/strict'
import { DEFAULT_TERMS, describeTerms, sameTerms } from '@shared/coding.js'

let n = 0; const ok = (m: string) => { n++; console.log('  ok', m) }

console.log('the terms are described to the model only where they say something')
{
  assert.equal(describeTerms(DEFAULT_TERMS, 'run'), ''); ok('the defaults add nothing to the instructions')
  const t = { alsoRead: ['/srv/lib'], network: true, install: true }
  const run = describeTerms(t, 'run')
  assert.ok(run.includes('also read, but not change, `/srv/lib`') && run.includes('use the network') && run.includes('install dependencies')); ok('every term granted is stated, with the extra root by its full path')
  const edit = describeTerms(t, 'edit')
  assert.ok(edit.includes('/srv/lib') && !edit.includes('network') && !edit.includes('install')); ok('outside run mode the network and installs are not mentioned, since no command runs')
  assert.ok(sameTerms(DEFAULT_TERMS, { alsoRead: [], network: false, install: false }) && !sameTerms(DEFAULT_TERMS, t)); ok('equal terms compare equal')
}

console.log(`\n${n} assertions passed`)
