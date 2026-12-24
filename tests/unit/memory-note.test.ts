import assert from 'node:assert/strict'
import {
  EMPTY_MEMORY_NOTES,
  MEMORY_NOTE_CHARS,
  USER_NOTE_CHARS,
  clampNote,
  estimateNoteTokens,
  memoryPromptTokens,
  normalizeMemoryNotes,
  noteChars,
  renderMemoryPrompt,
  withMemoryPrompt
} from '../../src/shared/memoryNote.js'
import { projectConversation } from '../../src/context/project.js'
import { projectedPromptTokens } from '../../src/context/compact.js'
import { createLlamaMock } from '../../src/renderer/src/tauri/llamaMock.js'
import type { ConversationView } from '../../src/shared/types.js'

let n = 0
const ok = (m: string): void => {
  n++
  console.log('  ok', m)
}

const chat = (extra: Partial<ConversationView> = {}): ConversationView => ({
  id: 'c1',
  title: 't',
  createdAt: 1,
  updatedAt: 1,
  systemPrompt: '',
  messages: [],
  tools: [],
  compaction: null,
  autoCompact: true,
  settings: { temperature: 0.8, topP: 0.95, topK: 40, minP: 0.05, repeatPenalty: 1.1, maxTokens: -1 },
  ...extra
})

console.log('caps')
{
  assert.equal(USER_NOTE_CHARS, 1375)
  assert.equal(MEMORY_NOTE_CHARS, 2200)
  ok('the caps match the sizes that kept a small model inside its window')

  const over = 'a'.repeat(USER_NOTE_CHARS + 40)
  assert.equal(noteChars(clampNote(over, USER_NOTE_CHARS)), USER_NOTE_CHARS)
  ok('text past the cap is cut, not stored')

  const clamped = normalizeMemoryNotes({
    userNote: 'u'.repeat(USER_NOTE_CHARS + 8),
    memoryNote: 'm'.repeat(MEMORY_NOTE_CHARS + 8)
  })
  assert.equal(noteChars(clamped.userNote), USER_NOTE_CHARS)
  assert.equal(noteChars(clamped.memoryNote), MEMORY_NOTE_CHARS)
  ok('both notes are capped when they are normalised')
}

console.log('\npersistence')
{
  const api = createLlamaMock()
  assert.deepEqual(await api.settings.memory(), EMPTY_MEMORY_NOTES)
  ok('a first run starts with empty notes')

  const saved = await api.settings.setMemory({
    userNote: 'Prefers short answers.',
    memoryNote: 'The project is Lowerbeam.'
  })
  assert.equal(saved.userNote, 'Prefers short answers.')
  assert.equal(saved.memoryNote, 'The project is Lowerbeam.')
  assert.deepEqual(await api.settings.memory(), saved)
  ok('saved notes come back on the next read')

  const capped = await api.settings.setMemory({
    userNote: 'u'.repeat(USER_NOTE_CHARS + 12),
    memoryNote: 'm'.repeat(MEMORY_NOTE_CHARS + 12)
  })
  assert.equal(noteChars(capped.userNote), USER_NOTE_CHARS)
  assert.equal(noteChars(capped.memoryNote), MEMORY_NOTE_CHARS)
  assert.deepEqual(await api.settings.memory(), capped)
  ok('a save that exceeds the cap is stored at the cap')
}

console.log('\nprompt injection')
{
  assert.equal(renderMemoryPrompt(EMPTY_MEMORY_NOTES), '')
  assert.equal(renderMemoryPrompt({ userNote: '  ', memoryNote: '\n' }), '')
  assert.equal(withMemoryPrompt('Be brief.', EMPTY_MEMORY_NOTES), 'Be brief.')
  ok('empty notes leave the system prompt unchanged')

  const turns = projectConversation(chat({ systemPrompt: 'Be brief.' }), EMPTY_MEMORY_NOTES)
  assert.equal(turns.length, 1)
  assert.equal(turns[0]!.content, 'Be brief.')
  ok('an empty pair adds no extra turn')

  const blank = projectConversation(chat(), EMPTY_MEMORY_NOTES)
  assert.equal(blank.length, 0)
  ok('and a chat with no system prompt still sends none')
}
{
  const notes = { userNote: 'Call me Gio.', memoryNote: 'Ship the memory note.' }
  const prompt = renderMemoryPrompt(notes)
  assert.ok(prompt.includes('About the user:\nCall me Gio.'))
  assert.ok(prompt.includes('About the work:\nShip the memory note.'))
  ok('non-empty notes are labelled and kept apart')

  const withSystem = projectConversation(chat({ systemPrompt: 'Be brief.' }), notes)
  assert.equal(withSystem[0]!.role, 'system')
  assert.ok(withSystem[0]!.content.startsWith(prompt))
  assert.ok(withSystem[0]!.content.endsWith('Be brief.'))
  ok('the notes lead the conversation system prompt')

  const alone = projectConversation(chat(), notes)
  assert.equal(alone.length, 1)
  assert.equal(alone[0]!.role, 'system')
  assert.equal(alone[0]!.content, prompt)
  ok('and stand as the system prompt when the chat has none')

  const over = {
    userNote: `Name: ${'x'.repeat(USER_NOTE_CHARS)}`,
    memoryNote: ''
  }
  const sent = projectConversation(chat(), over)[0]!.content
  assert.ok(!sent.includes('x'.repeat(USER_NOTE_CHARS)))
  assert.ok(noteChars(clampNote(over.userNote, USER_NOTE_CHARS)) === USER_NOTE_CHARS)
  ok('prompt assembly cuts a note that arrived over the cap')
}

console.log('\ntoken estimate')
{
  const notes = { userNote: 'Prefers short answers.', memoryNote: '' }
  const block = renderMemoryPrompt(notes)
  assert.equal(memoryPromptTokens(notes), estimateNoteTokens(block))
  assert.equal(memoryPromptTokens(EMPTY_MEMORY_NOTES), 0)
  ok('the estimate is zero when nothing will be sent')

  const empty = projectedPromptTokens(chat({ systemPrompt: 'Be brief.' }), '')
  const withNotes = projectedPromptTokens(chat({ systemPrompt: 'Be brief.' }), '', notes)
  assert.equal(withNotes, empty + memoryPromptTokens(notes))
  ok('before the first reply, the window count includes the notes')
}

console.log(`\n${n} assertions passed`)
