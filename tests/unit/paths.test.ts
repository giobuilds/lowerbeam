import assert from 'node:assert/strict'
import { fileName, folderOf, parentName, shortPath } from '@shared/paths.js'
import { savedNote } from '@shared/chatFiles.js'
import { modelIdOf } from '@shared/served.js'
import { urlHidesPath } from '@shared/sharedProfile.js'

let pass = 0
const t = (name: string, fn: () => void) => { fn(); pass++; console.log('  ok', name) }

console.log('paths')
t('a file and its folders are named on Linux and on Windows', () => {
  for (const path of ['/home/me/models/a.gguf', 'C:\\Users\\me\\models\\a.gguf', 'C:/Users/me/models/a.gguf', '\\\\nas\\share\\models\\a.gguf']) {
    assert.deepEqual([fileName(path), parentName(path), shortPath(path)], ['a.gguf', 'models', 'models/a.gguf'], path)
  }
  assert.equal(folderOf('C:\\models\\a.gguf'), 'C:\\models')
  assert.equal(folderOf('/models/a.gguf'), '/models')
  assert.equal(folderOf('a.gguf'), '')
})
t('a path too short to shorten is shown whole', () => {
  for (const path of ['/srv', '/', 'a.gguf', 'C:\\']) assert.equal(shortPath(path), path)
})
t('a backslash is part of a name on Linux', () => {
  assert.equal(fileName('/home/me/a\\b.gguf'), 'a\\b.gguf')
  assert.equal(folderOf('/home/me/a\\b.gguf'), '/home/me')
})
t('what is shown of a path follows', () => {
  assert.equal(modelIdOf('C:\\models\\Qwen-Q4.gguf'), 'Qwen-Q4')
  assert.equal(savedNote('C:\\Users\\me\\Documents\\notes.md'), 'Saved to Documents')
  assert.equal(urlHidesPath('https://example.com/?model=a.gguf', 'C:\\Users\\me\\a.gguf'), true)
  assert.equal(urlHidesPath('https://example.com/?model=C:\\Users\\me\\a.gguf', 'C:\\Users\\me\\a.gguf'), false)
})

console.log(`\n${pass} assertions passed`)
