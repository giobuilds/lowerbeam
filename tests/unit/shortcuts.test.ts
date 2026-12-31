import assert from 'node:assert/strict'
import { shortcut } from '../../src/shared/shortcuts.js'

let n = 0
const press = (key: string, code = '', held = ''): ReturnType<typeof shortcut> =>
  shortcut({ key, code, ctrlKey: held.includes('c'), shiftKey: held.includes('s'), altKey: held.includes('a'), metaKey: held.includes('m') })
const is = (got: unknown, want: unknown): void => {
  assert.equal(got, want)
  n++
}

is(press('n', 'KeyN', 'c'), 'chat:new')
is(press('N', 'KeyN', 'c'), 'chat:new') // caps lock
is(press('2', 'Digit2', 'c'), 'tab:coding')
is(press('é', 'Digit2', 'c'), 'tab:coding') // a French keyboard
is(press('3', 'Digit3', 'c'), 'tab:models')
is(press('5', 'Digit5', 'c'), 'tab:settings')
is(press('9', 'Digit9', 'c'), null)
is(press('0', 'Numpad0', 'c'), 'view:zoom-reset')
is(press('=', 'Equal', 'c'), 'view:zoom-in')
is(press('+', 'Equal', 'cs'), 'view:zoom-in')
is(press('R', 'KeyR', 'cs'), 'models:rescan')
is(press('r', 'KeyR', 'c'), 'view:reload')
is(press('F11', 'F11'), 'view:fullscreen')
is(press('F1', 'F1'), 'help:flags')

// Typing stays typing.
is(press('n', 'KeyN'), null)
is(press('Enter', 'Enter'), null)
is(press('c', 'KeyC', 'c'), null)
is(press('Z', 'KeyZ', 'cs'), null)
is(press('@', 'Digit2', 'ca'), null) // AltGr
is(press('n', 'KeyN', 'm'), null)

console.log(`${n} assertions passed`)
