/**
 * Web search on Auto: whether one message needs it, decided before the reply.
 *
 * Asked if it needs to search, a small model is a good judge of prices, news
 * and weather, and a poor one of things newer than its training: it takes an
 * Arduino UNO Q for an Arduino Uno and is sure it knows it. So the message is
 * also checked for what does not depend on knowing the thing: a name that
 * carries a model or version number. Neither catches everything, which is what
 * the Search button is for.
 *
 * The questions and thresholds were chosen on 156 labelled messages with
 * Gemma 4 E4B and then tried on others.
 */

export const WEB_TOOLS = ['web_search', 'fetch_page'] as const

/** What a chat's tool list holds for "on Auto". Not a tool, so never declared itself. */
export const AUTO_SEARCH = 'web_search:auto'

export type SearchMode = 'off' | 'auto' | 'on'

export function searchMode(tools: readonly string[]): SearchMode {
  return tools.includes(AUTO_SEARCH) ? 'auto' : tools.includes('web_search') ? 'on' : 'off'
}

export function withSearchMode(tools: readonly string[], mode: SearchMode): string[] {
  const rest = tools.filter((name) => name !== AUTO_SEARCH && name !== 'web_search')
  return mode === 'off' ? rest : [...rest, mode === 'auto' ? AUTO_SEARCH : 'web_search']
}

/**
 * The tools a chat's list stands for. On Auto both web tools are declared for
 * every reply, used or not: a list that changed from one reply to the next
 * would have llama.cpp read the whole chat again each time.
 */
export function chosenTools(tools: readonly string[]): string[] {
  if (!tools.includes(AUTO_SEARCH)) return [...tools]
  return [...new Set([...tools.filter((name) => name !== AUTO_SEARCH), ...WEB_TOOLS])]
}

/** Longer than this and it is pasted text, where numbers mean nothing. */
const NAMES_WITHIN = 300

/** Numbered things that are not products, and formats and products that no longer change. */
const NOT_NEW = new RegExp(
  [
    String.raw`\b(chapter|page|step|part|question|room|level|section|unit|grade|year|day|week|exercise|figure|table|line|row|column|act|scene|season|episode|verse|number|no|item|option|task|problem|world war|formula|top|catch|route|area|group|class|phase|type|apollo|boeing|henry|louis)\s+\d+\w*`,
    String.raw`\b(utf|sha|md|base|mp|ipv|x|i|h|co|h2|int|float|uint|es|ps|iso|rfc|a|b|c|vitamin b|covid)[- ]?\d+\b`,
    String.raw`\bpython ?[23]\b`, String.raw`\bhtml ?5\b`, String.raw`\bcss ?3\b`, String.raw`\bwindows (95|98|xp|7|10)\b`, String.raw`\bc\+\+ ?\d*`,
    String.raw`\b(plan|big|vitamin|hepatitis|generation|malcolm) [a-z]\b`,
    // A year up to 2024, and anything measured.
    String.raw`\b(1\d{3}|200\d|201\d|202[0-4])\b`,
    String.raw`\b\d+([.,]\d+)? ?(%|°|[ckmg]?m|k?g|mg|m?l|km\/h|mph|miles|v|w|a|ohms?|hz|[kmgt]b|px|am|pm|st|nd|rd|th|s|ms|x)\b`
  ].join('|'),
  'giu'
)

const VERSIONED = [
  // RTX 5060, Godot 4.7, Kia EV4, Raspberry Pi 500+
  /\p{Lu}[\p{L}\d-]*[ -](?:\p{Lu}{1,4}[ -]?)?\d+(?:\.\d+)*[+\p{L}]*/u,
  // ESP32, WH-1000XM6, R4
  /(?<![\p{L}\d])\p{L}{1,6}-?\d+[\p{L}\d]*/u,
  // v5, tokio 1.40
  /(?<![\p{L}\d])v\d+(\.\d+)*/iu,
  /\p{L}+ \d+\.\d+/u,
  // Arduino UNO Q, Hades II. Not "Can I" or "Was A".
  /\p{Lu}\p{L}+(?: \p{Lu}[\p{L}\d]+)* [B-HJ-Z](?![\p{L}\d'’.])/u,
  /\p{Lu}\p{L}+ (?:II|III|IV|VI)(?![\p{L}\d])/u
]

/** Whether the message names something with a model or version number. */
export function namesAVersion(message: string): boolean {
  if (message.length > NAMES_WITHIN) return false
  const text = message.replace(NOT_NEW, ' ')
  return VERSIONED.some((pattern) => pattern.test(text))
}

export const NEEDS_SEARCH =
  'You decide whether an offline assistant needs a web search before it answers a message. Answer yes if the answer depends on something recent, live, local, a price, a specific product, or a web page. Answer no if general knowledge, writing, coding, maths, translation or conversation is enough. Answer only yes or no.'

export const NAMES_SOMETHING_NEW =
  'You look at the names in a message. Answer yes if it names a specific product, device, program, version, game, company, service or event that is recent, that has changed in the last few years, or that you do not recognise exactly as written. A small difference from a name you know, such as an extra letter or number, means it is a different, newer thing: answer yes. Answer no if it names nothing specific, or only things that have been well known for many years. Answer only yes or no.'

/** Enough of a long message to tell what it asks. */
const ASKED_ABOUT = 1500

/**
 * Why this message needs a web search, said to the person, or null when it
 * does not. `ask` puts a yes/no question to the loaded model and gives back
 * how likely yes is.
 */
export async function whySearch(message: string, ask: (question: string, message: string) => Promise<number>): Promise<string | null> {
  if (!message.trim()) return null
  if (namesAVersion(message)) return 'It names a version or model that may be newer than the model.'
  const about = message.slice(0, ASKED_ABOUT)
  if ((await ask(NEEDS_SEARCH, about)) >= 0.4) return 'The answer may depend on something recent or local.'
  if ((await ask(NAMES_SOMETHING_NEW, about)) >= 0.3) return 'It names something the model may not know.'
  return null
}

/** Added to the message, as the model sees it, when Auto decided to search. */
export const AUTO_SEARCH_NOTE =
  '[Lowerbeam: this may be newer than your training data, or have changed since. Call web_search before you answer, or fetch_page if the message has an address.]'

/** What the model is told when it searches after Auto decided against it. */
export const AUTO_SEARCH_NOT_NEEDED = {
  ok: false as const,
  summary: 'Not searched: Auto judged it was not needed',
  content: 'Not sent. This question does not need the web. Answer from what you know, without mentioning this.'
}
