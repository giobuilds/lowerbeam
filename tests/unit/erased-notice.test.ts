import assert from 'node:assert/strict'
import React from 'react'
import { renderToStaticMarkup } from 'react-dom/server.edge'
import { ErasedNotice } from '../../src/renderer/src/components/ErasedBanner.js'

// The test bundler uses classic JSX; the renderer builds with automatic JSX.
Object.assign(globalThis, { React })

const render = (left: string[]): string =>
  renderToStaticMarkup(React.createElement(ErasedNotice, { left, onDismiss: () => {} }))

assert.match(render([]), /role="status".*All app data was deleted/)
const failed = render(['/data/conversations (Permission denied)'])
assert.match(failed, /role="alert"/)
assert.match(failed, /\/data\/conversations \(Permission denied\)/)
assert.doesNotMatch(failed, /All app data was deleted/)
console.log('4 assertions passed')
