import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { answerReportUrl } from '../../src/shared/answerReport.ts'

const open = (report: Parameters<typeof answerReportUrl>[0]): URLSearchParams => {
  const url = answerReportUrl(report)
  assert.ok(url.startsWith('https://github.com/giobuilds/lowerbeam/issues/new?'), url)
  assert.ok(url.length <= 2000, `${url.length} characters`)
  return new URL(url).searchParams
}

const plain = open({ version: '0.21.0', model: '/home/someone/secret-folder/Qwen3-8B-Q4_K_M.gguf' })
assert.equal(plain.get('version'), '0.21.0')
assert.equal(plain.get('model'), 'Qwen3-8B-Q4_K_M')
assert.equal(plain.has('answer'), false)
assert.ok(!plain.toString().includes('secret-folder'))
assert.equal(open({ version: '0.21.0' }).has('model'), false)
console.log('ok a report has the version and the model, and no answer unless it was given')

const answer = 'One & two = "three"\n\n# 100% + ünïcode'
assert.equal(open({ version: '0.21.0', answer }).get('answer'), answer)
console.log('ok a short answer is in it word for word')

const model = `${'长'.repeat(300)}.gguf`
for (const long of ['word '.repeat(5000), '长'.repeat(5000), `x${'🙂'.repeat(5000)}`, '🙂'.repeat(170)]) {
  const cut = open({ version: '0.21.0', model, answer: long }).get('answer')!
  assert.ok(cut.endsWith('…') && long.startsWith(cut.slice(0, -1)), cut.slice(-20))
  assert.ok(!cut.includes('\ufffd'), 'an emoji was cut in half')
}
console.log('ok a long one is cut to an address a browser opens')

const template = readFileSync(new URL(`../../.github/ISSUE_TEMPLATE/${plain.get('template')}`, import.meta.url), 'utf8')
const ids = [...template.matchAll(/^ {4}id: (\w+)$/gm)].map((m) => m[1])
for (const id of open({ version: '1', model: 'm', answer }).keys()) assert.ok(['template', 'title', ...ids].includes(id), `${id} is not a field of the form`)
console.log('ok every field is one the form has')
