/**
 * How many times one reply may search the web.
 *
 * The default engine refuses after about two rapid requests, and a small model
 * spends both on rephrased queries, then keeps calling the tool until the turn
 * is cut off with no answer. The loop matches that limit: one search is sent
 * per step, two per reply, and a rate limit ends searching immediately.
 *
 * The tool stays declared after the budget is spent. llama.cpp caches the
 * prompt prefix, and the tool list is part of that prefix: dropping
 * `web_search` mid-reply would force the whole prompt to be read again. A
 * third search is answered with SEARCH_CLOSED instead.
 */

export const WEB_SEARCH = 'web_search'

/** Real searches one reply may send. DuckDuckGo's HTML endpoint allows about two. */
export const SEARCHES_PER_REPLY = 2

/** Shown on the tool result when the engine refused. The loop treats this as final. */
export const SEARCH_RATE_LIMITED = 'Search is rate limited'

export const HELD_THIS_STEP = {
  ok: false as const,
  summary: 'Not sent',
  content: 'Not sent. One search already ran for this step.'
}

export const SEARCH_CLOSED = {
  ok: false as const,
  summary: 'Not sent',
  content:
    'Not sent. Web search is no longer available for this reply. Answer from what you have, or read a page a search already found.'
}

/**
 * Added to the message, as the model sees it, when the person asked for a
 * search. A small model does not know what it does not know: asked whether it
 * needs to search for a board newer than its training, it is sure it does not.
 */
export const SEARCH_FIRST =
  '[The user asked for a web search. What you remember may be out of date. Call web_search before you answer.]'

/** The search made for a model that answered without one: the person's own words. */
export function searchFor(message: string): string {
  return [...message.replace(/\s+/g, ' ').trim()].slice(0, 200).join('')
}

export interface SearchBudget {
  used: number
  limited: boolean
}

export function searchOpen(budget: SearchBudget): boolean {
  return !budget.limited && budget.used < SEARCHES_PER_REPLY
}

/** The one search in this step that may be sent, and the ones that must not. */
export function partitionSearches<T extends { name: string }>(
  calls: T[],
  open: boolean
): { send: T | null; held: T[] } {
  const searches = calls.filter((call) => call.name === WEB_SEARCH)
  if (!open || searches.length === 0) return { send: null, held: searches }
  return { send: searches[0] ?? null, held: searches.slice(1) }
}

/**
 * Tools declared on one round of a Chat reply.
 *
 * The list is the same for every round that may still call tools, including
 * after the search budget is spent. The last round is sent with none, so a
 * model that would keep calling answers from what it already has.
 */
export function toolsForReplyRound<T>(tools: readonly T[], lastRound: boolean): T[] {
  return lastRound ? [] : [...tools]
}
