import assert from 'node:assert/strict'
import { chatStep, siteOf, sourcesOf } from '@shared/chatSteps.js'
import type { ToolCallView } from '@shared/types.js'

let n = 0
const ok = (what: string): void => {
  n++
  console.log('  ok', what)
}
const call = (name: string, args: object | string, more: Partial<ToolCallView> = {}): ToolCallView => ({ id: 'a', name, argumentsJson: typeof args === 'string' ? args : JSON.stringify(args), ...more })
const line = (one: ToolCallView): string => {
  const { says, what, more, tone } = chatStep(one)
  return [says, what, more, tone].filter(Boolean).join(' | ')
}
const done = { ok: true, summary: 'done', content: 'x' }

assert.equal(line(call('web_search', { query: 'ferry times' }, done)), 'Searched the web for | “ferry times”')
assert.equal(line(call('search_documents', { query: 'pets' }, done)), 'Searched your documents for | “pets”')
assert.equal(line(call('fetch_page', { url: 'https://www.example.org/a/b?c' }, done)), 'Read | example.org')
assert.equal(line(call('fetch_page', { url: 'https://example.org' }, { ...done, sources: [{ title: 'Ferries', url: 'https://example.org' }] })), 'Read | Ferries')
assert.equal(line(call('calculate', { expression: '1 + 1' }, { ...done, summary: '1 + 1 = 2' })), 'Calculated | 1 + 1 = 2')
assert.equal(line(call('date_time', { start: 'now' }, { ...done, summary: 'It is Friday.' })), 'It is Friday')
assert.equal(line(call('notes__add', { text: 'x' }, done)), 'Used | add on notes')
ok('what was done is one line, in plain words')

assert.equal(line(call('web_search', { query: 'q' })), 'Searching the web for | “q”')
assert.equal(chatStep(call('web_search', { query: 'q' })).running, true)
assert.equal(chatStep(call('web_search', { query: 'q' }, { awaiting: true })).running, false)
assert.equal(line(call('create_file', { name: '../plan.md', content: '' })), 'Writing | plan.md')
// The arguments come in piece by piece, and a model can get them wrong.
assert.equal(line(call('web_search', '{"que')), 'Searching the web')
assert.equal(line(call('calculate', { expression: 5 })), 'Calculating | 5')
assert.equal(line(call('web_search', '[1]', done)), 'Searched the web')
ok('a call that is under way says so, also before its arguments are there')

const not = (summary: string, content: string): string => line(call('web_search', { query: 'q' }, { ok: false, summary, content }))
assert.equal(not('Not run', 'The person declined the call to web_search. Do not call it again unless they ask.'), 'Search the web for | “q” | not run')
assert.equal(not('Not sent', 'Not sent. One search already ran for this step.'), 'Search the web for | “q” | not run')
assert.equal(not('Not searched: Auto judged it was not needed', 'Not sent.'), 'Search the web for | “q” | not run')
assert.equal(not('Stopped', 'The reply was stopped while this was running. It may still have finished.'), 'Search the web for | “q” | stopped')
ok('what was held back or stopped is not shown as a failure')
assert.equal(not('Search is rate limited', 'The search engine is temporarily refusing requests. Do not rephrase and retry'), 'Search the web for | “q” | the search engine is busy | bad')
assert.equal(line(call('fetch_page', { url: 'https://a.example/' }, { ok: false, summary: 'fetch_page failed', content: 'The tool failed: The page answered 404. Try another.' })), 'Read | a.example | The page answered 404 | bad')
assert.equal(line(call('fetch_page', {}, { ok: false, summary: 'fetch_page failed' })), 'Read | failed | bad')
ok('a failure says why, without what is meant for the model')

assert.equal(line(call('web_search', { query: 'q' }, { ...done, reason: 'It names a version.' })), 'Searched the web for | “q” | Auto')
assert.equal(line(call('web_search', { query: 'q' }, { ...done, summary: 'Searched “q” — nothing found' })), 'Searched the web for | “q” | nothing found')
ok('a search says when Auto asked for it, and when it found nothing')

const page = { title: 'Ferries', url: 'https://example.org/a' }
const passage = (at: number): { title: string; url: string; file: string } => ({ title: `[${at}] bill.pdf, page ${at}`, url: '', file: 'bill.pdf' })
assert.deepEqual(sourcesOf([call('web_search', {}, { sources: [page, { title: 'B', url: 'https://b.example' }] }), call('fetch_page', {}, { sources: [page] }), call('web_search', {})]).map((s) => s.title), ['Ferries', 'B'])
assert.equal(sourcesOf([call('search_documents', {}, { sources: [passage(1), passage(2)] })]).length, 2)
assert.deepEqual([siteOf('https://www.example.org/x'), siteOf('not an address'), siteOf('')], ['example.org', 'not an address', ''])
ok('a page that was found and then read is one source, and two passages of a file are two')

console.log(`${n} assertions passed`)
