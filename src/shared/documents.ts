/** Searching the person's own documents: the parts that need no window. */

import type { ChatMessageView } from './types.js'

export const SEARCH_DOCUMENTS = 'search_documents'

/**
 * Whether a chat has passages from the documents in it. From then on a web tool
 * asks first: a page can carry words that make a model send on what it has read.
 */
export function hasPassages(messages: readonly ChatMessageView[]): boolean {
  return messages.some((message) => message.toolCalls?.some((call) => call.name === SEARCH_DOCUMENTS && call.sources?.length))
}

/** What pdf.js says about one run of text on a page. */
export interface PdfRun {
  str: string
  hasEOL: boolean
  /** Where it stands: the last two are its place from the left and from the bottom. */
  transform: number[]
  height: number
}

/** The text of a page, with an empty line where the page leaves room between paragraphs. */
export function pageText(runs: readonly PdfRun[]): string {
  let text = ''
  let last: PdfRun | null = null
  for (const run of runs) {
    if (run.str.trim()) {
      const down = last ? last.transform[5]! - run.transform[5]! : 0
      const high = Math.max(last?.height ?? 0, run.height)
      if (last && high > 0 && down > high * 1.8) text = `${text.trimEnd()}\n\n`
      // A new line that pdf.js does not mark, such as the next cell of a table.
      else if (last && high > 0 && down > high * 0.8 && !text.endsWith('\n')) text += '\n'
      last = run
    }
    text += run.str + (run.hasEOL ? '\n' : '')
  }
  // A word cut at the end of a line is one word.
  return text.replace(/(\p{L})-\n(?=\p{Ll})/gu, '$1').trim()
}
