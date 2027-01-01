import { SEARCH_DOCUMENTS } from './documents.js'
import { firstSentence, type Step } from './codingSteps.js'
import { CREATE_FILE, safeFileName } from './chatFiles.js'
import { CALCULATE, DATE_TIME } from './chatTools.js'
import { SEARCH_RATE_LIMITED, WEB_SEARCH } from './searchBudget.js'
import type { ToolCallView, ToolSource } from './types.js'

/** A tool call of a reply, in the words a run in Work has for its steps. */
export interface ChatStep extends Omit<Step, 'seq'> {
  /** It has no answer yet. */
  running: boolean
}

type Words = [icon: Step['icon'], done: string, todo: string, doing: string]

const TOOLS: Record<string, Words> = {
  [WEB_SEARCH]: ['search', 'Searched the web for', 'Search the web for', 'Searching the web for'],
  [SEARCH_DOCUMENTS]: ['folder', 'Searched your documents for', 'Search your documents for', 'Searching your documents for'],
  fetch_page: ['globe', 'Read', 'Read', 'Reading'],
  [CREATE_FILE]: ['file', 'Wrote', 'Write', 'Writing'],
  [CALCULATE]: ['sum', 'Calculated', 'Calculate', 'Calculating'],
  [DATE_TIME]: ['clock', 'Worked out', 'Work out', 'Working out']
}
const OTHER: Words = ['tools', 'Used', 'Use', 'Using']

/** Said of a call that was held back, which is not a failure. */
const NOT_RUN = /^Not (run|sent|searched)\b/

export function chatStep(call: ToolCallView): ChatStep {
  const [icon, done, todo, doing] = TOOLS[call.name] ?? OTHER
  const running = call.summary === undefined && !call.awaiting
  // Its answer is a sentence, which needs no words before it.
  if (call.name === DATE_TIME && call.ok && call.summary) return { icon, says: call.summary.replace(/\.$/, ''), running }
  const what = about(call)
  const says = running ? doing : call.ok === false || call.awaiting ? todo : done
  return { icon, says: what ? says : says.replace(/ for$/, ''), ...(what && { what }), ...outcome(call), running }
}

function outcome({ ok, summary = '', content = '', reason }: ToolCallView): Pick<ChatStep, 'more' | 'tone'> {
  if (ok !== false) return summary.endsWith('nothing found') ? { more: 'nothing found' } : reason ? { more: 'Auto' } : {}
  if (NOT_RUN.test(summary)) return { more: 'not run' }
  if (summary === 'Stopped') return { more: 'stopped' }
  if (summary === SEARCH_RATE_LIMITED) return { more: 'the search engine is busy', tone: 'bad' }
  return { more: firstSentence(content.replace(/^The tool failed: /, '')) || 'failed', tone: 'bad' }
}

/** What a call is about. Its arguments are what a model wrote, so nothing in them is counted on. */
function about(call: ToolCallView): string {
  const args = argumentsOf(call)
  const text = (name: string): string => (typeof args[name] === 'string' || typeof args[name] === 'number' ? String(args[name]).trim() : '')
  switch (call.name) {
    case WEB_SEARCH:
    case SEARCH_DOCUMENTS:
      return text('query') && `“${text('query')}”`
    case 'fetch_page':
      return call.sources?.[0]?.title || siteOf(text('url'))
    case CREATE_FILE:
      return text('name') && safeFileName(text('name'))
    // The answer has the question in it: 1 + 1 = 2.
    case CALCULATE:
      return (call.ok && call.summary) || text('expression')
    case DATE_TIME:
      return text('start')
  }
  // A tool of an MCP server: the server's id, and the tool's name.
  const [server, ...tool] = call.name.split('__')
  return tool.length ? `${tool.join('__')} on ${server}` : call.name
}

export function argumentsOf(call: Pick<ToolCallView, 'argumentsJson'>): Record<string, unknown> {
  try {
    const args: unknown = JSON.parse(call.argumentsJson)
    return typeof args === 'object' && args !== null && !Array.isArray(args) ? (args as Record<string, unknown>) : {}
  } catch {
    return {}
  }
}

/** The site an address is on, as people say it. */
export function siteOf(url: string): string {
  try {
    return new URL(url).host.replace(/^www\./, '') || url
  } catch {
    return url
  }
}

/** What the calls found, each once: a page is often found first and then read. */
export function sourcesOf(calls: readonly ToolCallView[]): ToolSource[] {
  const found = new Map<string, ToolSource>()
  for (const source of calls.flatMap((call) => call.sources ?? [])) {
    const key = source.file ? `${source.file} ${source.title}` : source.url
    if (!found.has(key)) found.set(key, source)
  }
  return [...found.values()]
}
