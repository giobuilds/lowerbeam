import { Marked } from 'marked'
import hljs from 'highlight.js/lib/common'
import DOMPurify from 'dompurify'

/**
 * Renders assistant output as markdown.
 *
 * Model output is untrusted text being turned into HTML, so the result is
 * sanitised before it reaches the DOM. Without this, a model could emit a
 * script tag or an event-handler attribute and have it run inside the app.
 */

const marked = new Marked({
  gfm: true,
  breaks: true,
  renderer: {
    code({ text, lang }: { text: string; lang?: string }): string {
      const language = lang && hljs.getLanguage(lang) ? lang : null
      const body = language
        ? hljs.highlight(text, { language }).value
        : escapeHtml(text)
      // The label and copy affordance live in the markup so a code block is
      // useful without extra wiring in React.
      return (
        `<div class="code-block" data-code="${encodeURIComponent(text)}">` +
        `<div class="code-head"><span>${language ?? 'text'}</span>` +
        `<button type="button" class="code-copy">Copy</button></div>` +
        `<pre><code class="hljs">${body}</code></pre></div>`
      )
    }
  }
})

function escapeHtml(s: string): string {
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
}

function sanitize(html: string): string {
  return DOMPurify.sanitize(html, {
    ADD_ATTR: ['data-code'],
    // Links open externally via the window-open handler; anything else that
    // could execute is stripped by the default profile.
    FORBID_TAGS: ['style', 'form', 'input'],
    FORBID_ATTR: ['style']
  })
}

export function renderMarkdown(source: string): string {
  return sanitize(marked.parse(source, { async: false }))
}

/**
 * Text that is still growing, rendered block by block: a paragraph, a list, a
 * code block. A block that has not changed is not rendered again.
 *
 * Each block is sanitised by itself, so HTML left open in one is closed there.
 * The finished text is rendered whole, with renderMarkdown.
 */
export class MarkdownStream {
  private blocks: string[] = []
  private links = ''

  constructor(private readonly clean: (html: string) => string = sanitize) {}

  /** The blocks from the first that changed, which replace all that were there from it on. */
  update(source: string): { from: number; html: string[] } {
    const tokens = marked.lexer(source)
    // A link's address can come after the text that uses it.
    const links = JSON.stringify(tokens.links)
    const next = tokens.filter((token) => token.type !== 'space')
    let from = 0
    if (links === this.links) while (from < next.length && next[from]!.raw === this.blocks[from]) from++
    this.links = links
    this.blocks = next.map((token) => token.raw)
    return { from, html: next.slice(from).map((token) => this.clean(marked.parser([token]))) }
  }
}
