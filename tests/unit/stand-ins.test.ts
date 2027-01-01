import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'

// The stand-in for llama.cpp is written twice: for Linux, and for Windows. The
// app test runs with either, so both have to know the words it says to a model.
const known = (file: string): string[] => {
  const text = readFileSync(`src-tauri/tests/fixtures/${file}`, 'utf8')
  return [...new Set(text.match(/(?<=['"])\[[a-z ]+\](?=['"])|Call \(\\w\+__\\w\+\)/g))].sort()
}
const windows = known('fake-llama.mjs')
assert.ok(windows.length > 5, windows.join())
assert.deepEqual(known('fake-llama.sh'), windows)
console.log('2 assertions passed')
