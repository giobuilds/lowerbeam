import assert from 'node:assert/strict'
import { readFileSync, readdirSync, statSync } from 'node:fs'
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

// Contrast, from the stylesheet itself: WCAG asks 4.5:1 for text and 3:1 for
// the edge of a control you type into or pick from.
const luminance = (hex: string): number => {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const v = parseInt(hex.slice(i, i + 2), 16) / 255
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!
}
const contrast = (a: string, b: string): number => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x)
  return (hi! + 0.05) / (lo! + 0.05)
}
const tokens = (block: string): Record<string, string> =>
  Object.fromEntries([...block.matchAll(/--color-([a-z]+):\s*(#[0-9a-f]{6})/gi)].map((m) => [m[1]!, m[2]!.toLowerCase()]))
const dark = tokens(stripped.match(/@theme\s*\{([^}]*)\}/)![1]!)
const light = { ...dark, ...tokens(stripped.match(/:root\[data-theme='light'\]\s*\{([^}]*)\}/)![1]!) }
const bodyText = {
  dark: stripped.match(/\nbody\s*\{[^}]*?\bcolor:\s*(#[0-9a-f]{6})/i)![1]!,
  light: stripped.match(/:root\[data-theme='light'\] body\s*\{\s*color:\s*(#[0-9a-f]{6})/i)![1]!
}
for (const [name, theme, text] of [['dark', dark, bodyText.dark], ['light', light, bodyText.light]] as const) {
  for (const page of [theme.ink!, theme.panel!]) {
    for (const [what, colour, least] of [['body text', text, 4.5], ['text', theme.text!, 4.5], ['muted', theme.muted!, 4.5], ['accent', theme.accent!, 4.5], ['field border', theme.field!, 3]] as const) {
      if (what !== 'field border') {
        for (const surface of [theme.raised!, theme.hover!]) {
          assert.ok(contrast(colour, surface) >= least, `${name}: ${what} ${colour} on ${surface} is ${contrast(colour, surface).toFixed(2)}:1`)
        }
      }
      assert.ok(contrast(colour, page) >= least, `${name}: ${what} ${colour} on ${page} is ${contrast(colour, page).toFixed(2)}:1`)
    }
  }
}
ok('text, muted, accent and field borders meet WCAG contrast on both backgrounds in both themes')

const darkComment = stripped.match(/\.hljs-comment, \.hljs-quote \{ color: (#[0-9a-f]{6})/i)![1]!
assert.ok(contrast(darkComment, dark.ink!) >= 4.5, `dark code comments are ${contrast(darkComment, dark.ink!).toFixed(2)}:1`)
const lightSection = stripped.slice(stripped.indexOf(":root[data-theme='light']"))
for (const m of lightSection.matchAll(/\{\s*color:\s*(#[0-9a-f]{6})/gi)) {
  for (const page of [light.ink!, light.panel!]) {
    assert.ok(contrast(m[1]!, page) >= 4.5, `light remap ${m[1]} on ${page} is ${contrast(m[1]!, page).toFixed(2)}:1`)
  }
}
ok('code comments and every light-theme text colour meet 4.5:1')

// A pale Tailwind text colour tuned for the dark page vanishes on white unless
// the light theme remaps it, so every one the renderer uses must be remapped.
const sources = (dir: string): string[] =>
  readdirSync(dir).flatMap((f) => {
    const path = join(dir, f)
    return statSync(path).isDirectory() ? sources(path) : /\.tsx?$/.test(f) ? [readFileSync(path, 'utf8')] : []
  })
const renderer = sources(join(process.cwd(), 'src/renderer/src')).join('\n')
const pale = new Set(
  [...renderer.matchAll(/(?<![\w:-])((?:hover:)?text-(?:slate|rose|amber|emerald|violet|sky|orange)-(?:100|200|300|400)(?:\/\d+)?)(?![\w/-])/g)].map((m) => m[1]!)
)
const selectorOf = (cls: string): string => {
  const escaped = '.' + cls.replace(/:/g, '\\:').replace(/\//g, '\\/')
  return cls.startsWith('hover:') ? `${escaped}:hover` : escaped
}
const unmapped = [...pale].filter((cls) => !lightSection.includes(selectorOf(cls)))
assert.deepEqual(unmapped, [], `pale text with no light-theme colour: ${unmapped.join(' ')}`)
ok(`all ${pale.size} pale text colours the renderer uses have a light-theme colour`)

const faded = [...renderer.matchAll(/(?<![\w:])text-muted\/(\d+)/g)].map((m) => m[0])
assert.deepEqual(faded.filter((c) => !c.endsWith('/50')), [], 'muted text faded below 4.5:1 (only a disabled control may fade)')
ok('muted text is not faded below its contrast')

console.log(`\n${n} assertions passed`)
