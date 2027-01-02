import assert from 'node:assert/strict'
import React from 'react'
import { renderToStaticMarkup } from 'react-dom/server.edge'
import type { FitVerdict, HfFile, HfModel, RemoteFit } from '../../src/shared/types.js'
import { useDownloadStore, type Look } from '../../src/renderer/src/state/downloadStore.js'
import { Result } from '../../src/renderer/src/views/Downloads.js'

// The test bundler uses classic JSX; the renderer builds with automatic JSX.
Object.assign(globalThis, { React })

let n = 0
const ok = (m: string) => {
  n++
  console.log('  ok', m)
}
const turn = () => new Promise((done) => setTimeout(done, 0))

const file = (path: string, size: number, more: Partial<HfFile> = {}): HfFile => ({ path, size, shard: false, isProjector: false, isDraft: false, ...more })
const fit = (path: string, verdict: FitVerdict, placement = 'gpu'): RemoteFit => ({
  file: path, verdict, totalMiB: 5200, maxGpuLayers: null, note: null, tokensPerSecond: null, comfort: 'unknown', moe: false, placement, speedNotes: []
})
const files = [file('m-Q4_K_M.gguf', 5.7e9), file('m-Q8_0.gguf', 9.1e9), file('mmproj-m.gguf', 6e8, { isProjector: true })]
const model = (id: string): HfModel => ({ id, downloads: 1_200_000, likes: 3, gated: false, lastModified: null })

// What was asked for, and how to answer it.
const calls: string[] = []
const answers = new Map<string, { resolve: (look: { files: HfFile[]; fits: RemoteFit[] }) => void; reject: (err: Error) => void }>()
Object.assign(globalThis, {
  window: {
    llama: {
      downloads: {
        search: async () => ['a', 'b', 'c', 'd', 'e'].map(model),
        look: (repo: string) => {
          calls.push(`look ${repo}`)
          return new Promise((resolve, reject) => answers.set(repo, { resolve, reject }))
        },
        files: async (repo: string) => {
          calls.push(`files ${repo}`)
          return files
        },
        fit: async (repo: string) => {
          calls.push(`fit ${repo}`)
          return [fit('m-Q4_K_M.gguf', 'full'), fit('m-Q8_0.gguf', 'partial')]
        }
      }
    }
  }
})
const store = useDownloadStore.getState
const take = () => calls.splice(0)
const both = [fit('m-Q4_K_M.gguf', 'full'), fit('m-Q8_0.gguf', 'partial')]

console.log('the sizes of the models that were found')
{
  await store().search()
  for (const id of ['a', 'b', 'c', 'd', 'a']) store().look(id)
  assert.deepEqual(take(), ['look a', 'look b', 'look c'])
  answers.get('a')!.resolve({ files, fits: both })
  answers.get('b')!.reject(new Error('offline'))
  await turn()
  assert.deepEqual(take(), ['look d'])
  assert.deepEqual(Object.keys(store().looks), ['a'])
  store().look('b')
  assert.deepEqual(take(), [])
  assert.equal(store().error, null)
  ok('are asked for three at a time, once each, and one that fails says nothing')

  await store().expand('a')
  assert.deepEqual(take(), [])
  assert.deepEqual([store().files.length, store().fits['m-Q4_K_M.gguf']?.verdict, store().filesLoading, store().fitsLoading], [3, 'full', false, false])
  ok('are there at once when a model is opened')

  await store().expand('b')
  assert.deepEqual(take(), ['files b', 'fit b'])
  assert.equal(store().looks.b?.fits['m-Q8_0.gguf']?.verdict, 'partial')
  ok('are read when it is opened before they came')

  answers.get('c')!.resolve({ files, fits: [fit('m-Q4_K_M.gguf', 'full'), fit('m-Q8_0.gguf', 'unknown')] })
  await turn()
  await store().expand('c')
  assert.deepEqual(take(), ['fit c'])
  ok('are completed when it is opened and some were not known')

  await store().search()
  assert.deepEqual(store().looks, {})
  answers.get('d')!.resolve({ files, fits: both })
  await turn()
  assert.deepEqual(store().looks, {})
  store().look('a')
  assert.deepEqual(take(), ['look a'])
  ok('are asked for again after another search, which an answer to the last one does not disturb')
}

console.log('a row of the list')
{
  const row = (look?: Look) =>
    renderToStaticMarkup(React.createElement(Result, { model: model('someone/m-GGUF'), look, cardMiB: 8192, open: false, onOpen: () => {}, onSeen: () => {} })).replace(/<svg.*?<\/svg>/g, '')
  const text = (html: string) => html.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ').trim()
  const by = (...fits: RemoteFit[]): Look => ({ files, fits: Object.fromEntries(fits.map((f) => [f.file, f])) })
  assert.equal(text(row()), 'someone/m-GGUF ↓ 1.2M downloads')
  assert.equal(text(row(by(...both))), 'someone/m-GGUF 5.7 GB ↓ 1.2M downloads Fits')
  assert.match(row(by(...both)), /title="m-Q4_K_M\.gguf">5\.7 GB/)
  assert.equal(text(row(by(fit('m-Q4_K_M.gguf', 'cpu', 'wont-load')))), 'someone/m-GGUF 5.7 GB ↓ 1.2M downloads Won’t fit')
  assert.equal(text(row(by(fit('m-Q4_K_M.gguf', 'memory', 'cpu')))), 'someone/m-GGUF 5.7 GB ↓ 1.2M downloads Fits')
  assert.equal(text(row(by(fit('m-Q4_K_M.gguf', 'unknown')))), 'someone/m-GGUF 5.7 GB ↓ 1.2M downloads')
  ok('has the size to get and whether that fits, and claims nothing it does not know')
}

console.log(`\n${n} assertions passed`)
