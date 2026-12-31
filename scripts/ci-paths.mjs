#!/usr/bin/env node
/**
 * Which systems a change has to be tested on, for CI:
 *
 *   git diff --name-only HEAD^1 HEAD | node scripts/ci-paths.mjs
 *
 * prints `linux=true` and `windows=false`, the form a workflow step's output
 * takes. What differs between the two systems has a folder or a file of its own
 * (see src-tauri/README.md), so a change there cannot reach the other one.
 * Everything else that goes into the app is shared, and is tested on both. Docs
 * and the window's unit tests are in no package.
 */
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

/** The first that fits a file decides. */
export const RULES = [
  [/^(?!resources\/).*\.md$/, []],
  [/^src-tauri\/src\/platform\/linux\//, ['linux']],
  [/^src-tauri\/src\/platform\/windows\//, ['windows']],
  [/^src-tauri\/tests\/fixtures\/.*\.sh$/, ['linux']],
  [/^src-tauri\/tests\/fixtures\/.*\.(cmd|mjs)$/, ['windows']],
  [/^src-tauri\/(windows\/|tauri\.windows\.conf\.json$)/, ['windows']],
  [/^src-tauri\/linux\//, ['linux']],
  [/^scripts\/(smoke\/linux\.mjs|start-packages\.sh|llama-linux\.mjs)$/, ['linux']],
  [/^scripts\/(smoke\/windows|msix)\.mjs$/, ['windows']],
  // The Linux one asks it which build llama.cpp recommends.
  [/^scripts\/llama-windows\.mjs$/, ['linux', 'windows']],
  [/^scripts\/tiny-model\.mjs$/, ['linux', 'windows']],
  [/^(src|src-tauri|resources|scripts\/smoke)\//, ['linux', 'windows']],
  [/^(package(-lock)?\.json|vite\.tauri\.config\.ts|tsconfig(\.\w+)?\.json)$/, ['linux', 'windows']],
  [/^(scripts\/ci-paths\.mjs|\.github\/workflows\/ci\.yml)$/, ['linux', 'windows']]
]

/** @param {string[]} files */
export function systemsFor(files) {
  const reached = new Set(files.flatMap((file) => RULES.find(([pattern]) => pattern.test(file))?.[1] ?? []))
  return { linux: reached.has('linux'), windows: reached.has('windows') }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const files = readFileSync(0, 'utf8').split('\n').filter(Boolean)
  for (const [system, reached] of Object.entries(systemsFor(files))) console.log(`${system}=${reached}`)
}
