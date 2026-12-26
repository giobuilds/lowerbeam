import assert from 'node:assert/strict'
import { AUTO_SEARCH, NAMES_SOMETHING_NEW, NEEDS_SEARCH, chosenTools, namesAVersion, searchMode, whySearch, withSearchMode } from '@shared/autoSearch.js'

let n = 0
const ok = (m: string): void => { n++; console.log('  ok', m) }

console.log('a name with a model or version number may be newer than the model')
for (const message of [
  'What projects could I build with an Arduino UNO Q?', 'Que peut-on faire avec un Arduino UNO Q ?', 'Is the RTX 5060 Ti good for local AI?',
  'Give me project ideas for the ESP32-C5', 'Write a game in Godot 4.7', 'What do I need to know before buying a Kia EV4?', 'Find reviews of the Sony WH-1000XM6',
  'Arduino UNO Q ideas for a beginner', 'What can I build with a Raspberry Pi 500+?', 'Is Tailwind v5 out?', 'Tips for playing Hades II', 'Is the Arduino Nano R4 good for beginners?'
]) assert.ok(namesAVersion(message), message)
ok('products and versions are found, in any language')
for (const message of [
  'How do I blink an LED on an Arduino Uno?', 'What is 348 times 27?', 'Explain what sha256 is', 'Write a function that parses utf8 text', 'Summarise chapter 3 of Emma',
  'What happened in World War 2?', 'What was Windows 95?', "What's the difference between C and C++?", 'What happened in 1066?', 'What is the current in a circuit with 12 V and 4 ohms?',
  'Give me ideas for a party for a 6 year old', 'Can I borrow this?', 'Explain Big O notation', 'What did I do wrong here?', 'Convert 5 miles to kilometres'
]) assert.ok(!namesAVersion(message), message)
ok('quantities, dates, formats and numbered things are not')
assert.ok(!namesAVersion(`Fix this:\n${'const RTX5060 = 4.7\n'.repeat(20)}`)); ok('nor is anything in a long paste')

console.log('\nthe message is judged in as few questions as it takes')
{
  const judge = async (message: string, need: number, isNew: number): Promise<[boolean, number]> => {
    const asked: string[] = []
    const why = await whySearch(message, async (question) => { asked.push(question); return question === NEEDS_SEARCH ? need : isNew })
    assert.deepEqual(asked, [NEEDS_SEARCH, NAMES_SOMETHING_NEW].slice(0, asked.length))
    return [why !== null, asked.length]
  }
  assert.deepEqual(await judge('Arduino UNO Q ideas', 0, 0), [true, 0]); ok('a version number needs no question')
  assert.deepEqual(await judge('Who won?', 0.4, 0), [true, 1]); ok('a likely enough yes settles it')
  assert.deepEqual(await judge('What is Mistral Vibe?', 0.1, 0.3), [true, 2]); ok('a new name is asked about next')
  assert.deepEqual(await judge('Write a poem', 0.1, 0.1), [false, 2]); ok('and otherwise there is no search')
  assert.deepEqual(await judge('  ', 1, 1), [false, 0]); ok('an image with no words is not asked about')
}

console.log('\noff, auto and on')
{
  for (const mode of ['off', 'auto', 'on'] as const) {
    const tools = withSearchMode(['create_file', 'web_search', AUTO_SEARCH], mode)
    assert.equal(searchMode(tools), mode)
    assert.equal(tools[0], 'create_file')
  }
  ok('one replaces another, and the other tools stay')
  assert.deepEqual(chosenTools(['create_file', AUTO_SEARCH]), ['create_file', 'web_search', 'fetch_page'])
  assert.deepEqual(chosenTools(['web_search']), ['web_search']); ok('Auto declares both web tools, every time')
}
console.log(`\n${n} assertions passed`)
