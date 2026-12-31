import assert from 'node:assert/strict'
import type { DictationView } from '../../src/shared/types.js'
import { insertSpoken } from '../../src/shared/spoken.js'
import { createLlamaMock } from '../../src/renderer/src/tauri/llamaMock.js'

let n = 0
const ok = (m: string): void => {
  n++
  console.log('  ok', m)
}
const settle = (): Promise<void> => new Promise((done) => setTimeout(done, 5))

// ---- where the words go
const at = (marked: string, spoken: string): string => {
  const from = marked.indexOf('|')
  const to = marked.lastIndexOf('|')
  const { text, caret } = insertSpoken(marked.replaceAll('|', ''), from, to === from ? from : to - 1, spoken)
  return `${text.slice(0, caret)}|${text.slice(caret)}`
}
assert.equal(at('|', ' Hello. '), 'Hello.|')
assert.equal(at('Hello.|', 'How are you?'), 'Hello. How are you?|')
assert.equal(at('Hello.\n|', 'How are you?'), 'Hello.\nHow are you?|')
assert.equal(at('Write | please.', 'a poem'), 'Write a poem| please.')
assert.equal(at('Write| now', 'a poem'), 'Write a poem| now')
assert.equal(at('Write |now', 'a poem'), 'Write a poem |now')
assert.equal(at('(|)', 'quietly'), '(quietly|)')
ok('what is said goes where the cursor is, with the spaces someone would type')
assert.equal(at('Write |a song| please', 'a poem'), 'Write a poem| please')
assert.equal(at('Write |a song| please', '  '), 'Write a song| please')
ok('it replaces what is selected, and silence replaces nothing')

// ---- a microphone with nothing behind it
const llama = createLlamaMock()
Object.assign(globalThis, { window: { llama } })
const { useDictationStore } = await import('../../src/renderer/src/state/dictationStore.js')
const store = useDictationStore.getState

let asked: string[] = []
let view: DictationView = await llama.dictation.state()
let changed: (view: DictationView) => void = () => {}
let refuses: string | null = null
const says = (patch: Partial<DictationView>): void => changed((view = { ...view, ...patch }))
const note = (name: string) => async (): Promise<null> => (asked.push(name), null)

let answers: ((view: DictationView) => void) | null = null
llama.dictation.state = () => (answers ? new Promise((answer) => (answers = answer)) : Promise.resolve(view))
llama.dictation.onChanged = (cb) => ((changed = cb), () => {})
llama.dictation.start = async () => {
  asked.push('start')
  if (refuses) throw new Error(refuses)
  says({ phase: 'listening', talk: view.talk + 1, error: null })
  return view
}
llama.dictation.stop = note('stop')
llama.dictation.cancel = note('cancel')
llama.dictation.download = async () => (asked.push('download'), (view = { ...view, downloading: true }))
llama.dictation.remove = async () => (asked.push('remove'), (view = { ...view, ready: false }))

await store().load()
await store().toggle('chat')
assert.deepEqual([store().asking, store().box, asked], ['chat', null, []])
await store().toggle('chat')
assert.equal(store().asking, null)
ok('without the speech model it says what it needs, and the microphone stays off')

await store().toggle('chat')
await store().download()
assert.ok(store().view?.downloading)
says({ received: 5, downloading: false, error: 'The connection was lost.' })
assert.equal(store().error, 'The connection was lost.')
store().close()
says({ received: 6 })
assert.equal(store().error, null)
ok('a failed download is said once, and stays dismissed')

says({ ready: true, error: null })
asked = []
await store().toggle('chat')
assert.deepEqual([store().box, store().view?.phase, asked], ['chat', 'listening', ['start']])
await store().talk('work')
assert.deepEqual([store().box, asked], ['chat', ['start']])
ok('one message box is dictated into at a time')

// The page asks for the state as it opens, and someone clicks before the answer is there.
says({ phase: 'idle' })
answers = () => {}
const old = view
const loading = store().load()
asked = []
await store().toggle('chat')
answers(old)
await loading
says({ level: 0.5 })
assert.deepEqual([store().box, store().view?.phase, asked], ['chat', 'listening', ['start']])
answers = null
ok('an answer from before the click does not turn the microphone off')

let sent = false
const sending = store().finish().then(() => (sent = true))
says({ phase: 'writing' })
await settle()
assert.deepEqual([sent, asked], [false, ['start', 'stop']])
says({ phase: 'idle' })
await sending
assert.deepEqual([store().box, sent], [null, true])
await store().finish()
ok('sending waits for the last words')

asked = []
refuses = 'No microphone was found.'
await store().toggle('chat')
assert.deepEqual([store().box, store().opening, store().error], [null, false, refuses])
refuses = null
ok('a microphone that cannot be used says why')

asked = []
says({ phase: 'listening' })
assert.deepEqual(asked, ['cancel'])
says({ phase: 'idle' })
ok('a microphone that no button shows is turned off, as after a reload')

console.log(`\n${n} assertions passed`)
