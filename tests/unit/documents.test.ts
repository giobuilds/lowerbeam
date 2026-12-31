import assert from 'node:assert/strict'
import { hasPassages, pageText, type PdfRun } from '@shared/documents.js'
import type { ChatMessageView, DocumentsPdf, DocumentsView } from '@shared/types.js'
import { createLlamaMock } from '../../src/renderer/src/tauri/llamaMock.js'
import { subscribeToDocuments, useDocumentsStore } from '../../src/renderer/src/state/documentsStore.js'

let n = 0
const ok = (m: string): void => {
  n++
  console.log('  ok', m)
}

const run = (str: string, y: number, hasEOL = true): PdfRun => ({ str, hasEOL, transform: [1, 0, 0, 1, 72, y], height: 12 })
assert.equal(pageText([run('The agree-', 700), run('ment ends.', 686), run('', 686), run('Notice', 640), run('3 months', 640, false), run('Pets', 620, false)]), 'The agreement ends.\n\nNotice\n3 months\nPets')
assert.equal(pageText([run('A - B', 700), run('E-', 686), run('Mail', 672)]), 'A - B\nE-\nMail')
assert.equal(pageText([]), '')
ok('a page of a PDF reads as lines and paragraphs')

const chat = (name: string, sources?: Array<{ title: string; url: string }>): ChatMessageView[] => [
  { id: 'u', role: 'user', content: 'q', createdAt: 1 },
  { id: 'a', role: 'assistant', content: 'a', createdAt: 2, toolCalls: [{ id: 'c', name, argumentsJson: '{}', ok: true, sources }] }
]
const found = [{ title: '[1] a.md', url: '' }]
assert.deepEqual([hasPassages(chat('search_documents', found)), hasPassages(chat('search_documents')), hasPassages(chat('web_search', found)), hasPassages([])], [true, false, false, false])
ok('a chat has passages once a search found some')

const llama = createLlamaMock()
let changed: (view: DocumentsView) => void = () => {}
let queue: DocumentsPdf[] = []
const read: Array<[string, string[], string | null]> = []
const view = (more: Partial<DocumentsView> = {}): DocumentsView => ({ folder: 'C:/docs', documents: 0, reading: false, waiting: queue.length, missing: false, full: false, problems: [], moreProblems: 0, ...more })
llama.documents.onChanged = (cb) => {
  changed = cb
  return () => (changed = () => {})
}
llama.documents.state = async () => view()
llama.documents.nextPdf = async () => queue[0] ?? null
llama.documents.pdfText = async (file, _stamp, pages, problem) => {
  read.push([file, pages, problem])
  queue = queue.slice(1)
  changed(view())
  return null
}
;(globalThis as unknown as { window: unknown }).window = { llama }

let folders = 0
let [opened, closed, most, now] = [0, 0, 0, 0]
const reader = async () => {
  opened++
  return {
    read: async (data: string) => {
      most = Math.max(most, ++now)
      await new Promise((done) => setTimeout(done, 5))
      now--
      if (data === 'locked') throw new Error('it needs a password')
      return [data]
    },
    close: () => void closed++
  }
}
const settled = async (count: number): Promise<void> => {
  for (let i = 0; i < 200 && (read.length < count || closed < opened); i++) await new Promise((done) => setTimeout(done, 5))
}

const pdf = (file: string, data = file): DocumentsPdf => ({ file, stamp: [1, 2], data })
queue = [pdf('a.pdf'), pdf('b.pdf', 'locked'), pdf('c.pdf')]
const stop = subscribeToDocuments(() => void folders++, reader)
await settled(3)
assert.deepEqual(read, [['a.pdf', ['a.pdf'], null], ['b.pdf', [], 'it needs a password'], ['c.pdf', ['c.pdf'], null]])
assert.deepEqual([opened, closed, most, folders], [1, 1, 1, 1])
ok('the PDFs are read one at a time, and one that cannot be read stops nothing')

queue = [pdf('d.pdf')]
changed(view())
changed(view())
await settled(4)
assert.deepEqual([read.length, most, folders], [4, 1, 1])
changed(view({ folder: null }))
assert.deepEqual([folders, useDocumentsStore.getState().view?.folder], [2, null])
ok('one that is added later is read too, and the chat hears when the folder goes')

stop()
queue = [pdf('e.pdf')]
changed(view())
await new Promise((done) => setTimeout(done, 30))
assert.equal(read.length, 4)
ok('nothing is read once the window is done with it')

console.log(`\n${n} assertions passed`)
