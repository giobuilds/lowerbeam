import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { resolveTheme, THEME_CHOICES } from '../../src/shared/theme.js'

let n = 0
const ok = (m: string): void => {
  n++
  console.log('  ok', m)
}

// An explicit choice wins over the desktop, in both directions.
assert.equal(resolveTheme('light', true), 'light')
assert.equal(resolveTheme('light', false), 'light')
assert.equal(resolveTheme('dark', true), 'dark')
assert.equal(resolveTheme('dark', false), 'dark')
ok('light and dark ignore what the desktop prefers')

assert.equal(resolveTheme('system', true), 'dark')
assert.equal(resolveTheme('system', false), 'light')
ok('"Follow the system" takes the desktop setting')

for (const choice of THEME_CHOICES) {
  assert.ok(['light', 'dark'].includes(resolveTheme(choice, true)))
}
ok('every choice resolves to a paintable theme')

// The stylesheet has to follow the attribute. A media query cannot be
// overridden from the page, which is how Light once did nothing.
const css = readFileSync(join(process.cwd(), 'src/renderer/src/index.css'), 'utf8')
const stripped = css.replace(/\/\*[\s\S]*?\*\//g, '')

assert.ok(!/prefers-color-scheme/.test(stripped), 'colours must not hang off the media query')
ok('index.css does not use prefers-color-scheme')

assert.match(stripped, /:root\s*\{\s*color-scheme:\s*dark;/)
assert.match(stripped, /:root\[data-theme='light'\]\s*\{\s*color-scheme:\s*light;/)
ok('both themes declare color-scheme, so native controls match the page')

const rules = [...stripped.matchAll(/((?:[^{}]|\\\/)+)\{[^{}]*\}/g)].map((m) => m[1]!)
const lightStart = rules.findIndex((r) => r.includes(":root[data-theme='light']"))
assert.ok(lightStart >= 0)
for (const rule of rules.slice(lightStart)) {
  for (const selector of rule.split(',')) {
    assert.ok(
      selector.trim().startsWith(":root[data-theme='light']"),
      `light override is not scoped to the light theme: ${selector.trim()}`
    )
  }
}
ok('every light override is scoped to data-theme="light"')

console.log(`\n${n} assertions passed`)
