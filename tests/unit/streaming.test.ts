import assert from 'node:assert/strict'
import { setTimeout as delay } from 'node:timers/promises'
import { Marked } from 'marked'
import { MarkdownStream } from '../../src/renderer/src/api/markdown.js'
import { paced } from '../../src/renderer/src/state/paced.js'

let n = 0; const ok = (m: string) => { n++; console.log('  ok', m) }

const REPLY = `# Title

Some **bold** text with a [named link][docs] and a list:

- one
- two
  - nested

  still the list

1. first

| a | b |
| - | - |
| 1 | 2 |

\`\`\`js
const a = 1

const b = 2
\`\`\`

> quoted
> twice

Line one
line two

<details>

inside

</details>

    indented code

[docs]: https://example.com/docs
Last words.`

console.log('a growing reply ends as the same page as a whole one')
{
  const whole = new MarkdownStream((html) => html).update(REPLY)
  const stream = new MarkdownStream((html) => html)
  const page: string[] = []
  let drawn = 0
  for (let i = 1; i <= REPLY.length; i++) {
    const { from, html } = stream.update(REPLY.slice(0, i))
    page.splice(from, Infinity, ...html)
    drawn += html.length
  }
  assert.deepEqual(page, whole.html); ok('letter by letter')
  assert.ok(page.join('').includes('<a href="https://example.com/docs">named link</a>')); ok('a link whose address comes later is made one')
  assert.ok(drawn < REPLY.length * 2, `${drawn} blocks`); ok('drawing a block or two for each letter')
  // This app draws code blocks its own way.
  const plain = REPLY.replace(/```js[\s\S]*?```/, '').replace('    indented code\n', '')
  assert.equal(new MarkdownStream((html) => html).update(plain).html.join(''), new Marked({ gfm: true, breaks: true }).parse(plain)); ok('and the blocks together are what the whole text renders to')
}
{
  const stream = new MarkdownStream((html) => html)
  stream.update('One.\n\nTwo.\n\nThr')
  assert.deepEqual(stream.update('One.\n\nTwo.\n\nThree'), { from: 2, html: ['<p>Three</p>\n'] }); ok('what is finished is left alone')
  assert.deepEqual(stream.update('Another'), { from: 0, html: ['<p>Another</p>\n'] }); ok('a text that starts again is drawn again')
}

console.log('\na stream is drawn at a pace the window can keep')
{
  let text = ''; const shown: string[] = []
  const show = paced(() => shown.push(text), 20)
  for (let i = 0; i < 100; i++) { text += 'x'; show.soon(); if (i % 10 === 0) await delay(2) }
  assert.ok(shown.length >= 1 && shown.length < 15, `${shown.length} draws`); ok('pieces that arrive together are drawn together')
  show.now()
  assert.equal(shown.at(-1), 'x'.repeat(100)); ok('the end is drawn at once')
  const count = shown.length
  show.now(); await delay(60)
  assert.equal(shown.length, count); ok('and only once')
}
{
  const starts: number[] = []
  const slow = paced(() => { starts.push(performance.now()); while (performance.now() - starts.at(-1)! < 40); }, 10)
  const until = performance.now() + 400
  while (performance.now() < until) { slow.soon(); await delay(5) }
  slow.now()
  assert.ok(starts.length <= 6 && starts.length >= 2, `${starts.length} draws`); ok('slow drawing leaves the window most of the time')
}

console.log(`\n${n} assertions passed`)
