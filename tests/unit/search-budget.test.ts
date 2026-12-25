import assert from 'node:assert/strict'
import {
  HELD_THIS_STEP,
  SEARCH_CLOSED,
  SEARCHES_PER_REPLY,
  WEB_SEARCH,
  partitionSearches,
  searchOpen,
  toolsForReplyRound
} from '../../src/shared/searchBudget.js'

let n = 0
const ok = (label: string) => {
  n += 1
  console.log('  ok', label)
}

console.log('one search per step, two per reply')
{
  const calls = [
    { name: 'web_search', id: 'a' },
    { name: 'fetch_page', id: 'b' },
    { name: 'web_search', id: 'c' }
  ]
  const open = partitionSearches(calls, true)
  assert.equal(open.send?.id, 'a')
  assert.deepEqual(open.held.map((c) => c.id), ['c'])
  ok('the first search in a step is sent and the rest are held')

  const shut = partitionSearches(calls, false)
  assert.equal(shut.send, null)
  assert.equal(shut.held.length, 2)
  ok('once the reply is closed, no search is sent')

  assert.equal(searchOpen({ used: 0, limited: false }), true)
  assert.equal(searchOpen({ used: SEARCHES_PER_REPLY, limited: false }), false)
  assert.equal(searchOpen({ used: 1, limited: true }), false)
  ok('two real searches, or one rate limit, closes the reply')

  assert.match(HELD_THIS_STEP.content, /One search already ran/)
  assert.match(SEARCH_CLOSED.content, /no longer available/)
  ok('a held search tells the model not to rephrase')
}

console.log('the tool list stays the same after the search budget is spent')
{
  const tools = [
    { type: 'function', function: { name: WEB_SEARCH } },
    { type: 'function', function: { name: 'fetch_page' } }
  ]
  const first = toolsForReplyRound(tools, false)
  const afterBudget = toolsForReplyRound(tools, false)
  assert.deepEqual(first, tools)
  assert.deepEqual(afterBudget, first)
  assert.equal(afterBudget.some((tool) => tool.function.name === WEB_SEARCH), true)
  ok('web_search stays declared on every tool round, including after two searches')

  assert.deepEqual(toolsForReplyRound(tools, true), [])
  ok('the last round is still sent with no tools so the reply can end as an answer')

  const third = partitionSearches([{ name: WEB_SEARCH, id: 'third' }], searchOpen({ used: SEARCHES_PER_REPLY, limited: false }))
  assert.equal(third.send, null)
  assert.deepEqual(third.held.map((call) => call.id), ['third'])
  assert.match(SEARCH_CLOSED.content, /no longer available/)
  ok('a third search in the same reply is refused with the budget-reached result')
}

console.log(`\n${n} assertions passed`)
