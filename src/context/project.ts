import type { ChatMessageView, ConversationView, ToolCallView } from '@shared/types.js'
import type { ChatTurn } from '@shared/chatClient.js'
import { CREATE_FILE, chatFile } from '@shared/chatFiles.js'
import { sendableCalls } from '@shared/chatTools.js'
import { withMemoryPrompt, type MemoryNotes } from '@shared/memoryNote.js'

/**
 * What a conversation looks like to the model.
 *
 * The transcript on screen and the turns that are sent are different things,
 * and this is where they part: a compaction summary stands in for everything
 * it covers, older tool results shrink to their one-line summaries, and the
 * user's own words from the summarised range ride inside the summary turn.
 * Nothing here changes the conversation; it only decides what is sent.
 *
 * Lives outside the renderer because it is not about the renderer — the same
 * projection has to hold for a coding run reading a journal.
 */

/**
 * Tool results are kept in full only for the most recent assistant turn.
 *
 * A page fetched three questions ago is almost never what the next answer
 * needs, and at ~1,300 tokens a page it would otherwise be paid for on every
 * message for the rest of the conversation. Older results are replaced by
 * their one-line summary, which keeps the fact that a search happened and
 * what it found without the cost of what it returned.
 */
export const KEEP_FULL_RESULTS_FOR_TURNS = 1

/**
 * How much of the window earlier files may take, and the most in characters.
 *
 * A file is the exception to the rule above: "make it shorter" can come after
 * a change of subject, and a model that cannot see the file answers about
 * something else or makes one up. The newest version of each stays where it
 * was made, so the server still has it cached.
 */
const FILES_SHARE = 0.15
const FILES_MOST_CHARS = 8000

/**
 * The calls whose files are still sent: the newest version of each name while
 * they fit, and the newest file of all whatever its size, until a summary
 * covers it.
 */
function keptFiles(messages: readonly ChatMessageView[], covered: number, contextPerSlot: number | null): Set<ToolCallView> {
  const most = Math.min(FILES_MOST_CHARS, (contextPerSlot ?? 4096) * 4 * FILES_SHARE)
  const kept = new Set<ToolCallView>()
  const names = new Set<string>()
  let used = 0
  for (let i = messages.length - 1; i >= 0; i--) {
    for (const call of [...(messages[i]!.toolCalls ?? [])].reverse()) {
      const file = chatFile(call)
      if (!file || names.has(file.name)) continue
      names.add(file.name)
      const first = names.size === 1 && i > covered
      if (!first && used + file.content.length > most) continue
      used += file.content.length
      kept.add(call)
    }
  }
  return kept
}

/**
 * `declared` is the tools this reply offers. The newest reply's calls to them
 * are sent as the calls they were. Described in the reply's text instead, they
 * are something to copy: asked to change a file, a small model sometimes wrote
 * out the description of a new one, and said it was ready, without calling
 * anything. With search switched off since, it wrote out search results of its
 * own. A call to a tool that is not offered is copied just the same, so what
 * those returned goes with the person's message.
 */
export function projectConversation(
  conversation: ConversationView,
  notes?: MemoryNotes,
  declared: ReadonlySet<string> = new Set(),
  contextPerSlot: number | null = null
): ChatTurn[] {
  const turns: ChatTurn[] = []
  // The day the chat began goes here and never changes, so the start of the
  // prompt stays cached. With every message instead, a small model reads it out
  // to someone who said hello, or loses itself in why it was told.
  let day = conversation.messages.find((m) => m.role === 'user')?.day
  const began = day ? `This chat began on ${day}.` : ''
  const system = [withMemoryPrompt(conversation.systemPrompt, notes).trimEnd(), began].filter(Boolean).join('\n\n')
  if (system.trim()) {
    turns.push({ role: 'system', content: system })
  }

  const assistantTurns = conversation.messages.filter((m) => m.role === 'assistant')
  const recent = new Set(
    assistantTurns.slice(-KEEP_FULL_RESULTS_FOR_TURNS).map((m) => m.id)
  )

  // Everything the summary covers is represented by the summary alone. The
  // messages stay in the transcript; they simply stop being sent.
  const compaction = conversation.compaction
  let skipUntil = compaction
    ? conversation.messages.findIndex((m) => m.id === compaction.throughMessageId)
    : -1
  if (compaction && skipUntil === -1) skipUntil = -1 // a summary whose anchor is gone covers nothing
  const files = keptFiles(conversation.messages, skipUntil, contextPerSlot)
  if (compaction && skipUntil >= 0) {
    // The user's words go in the same turn rather than as replayed user turns:
    // several user messages in a row with no replies between them is not a
    // shape every chat template accepts.
    const asked = compaction.userMessages.length
      ? `\n\nEarlier, the user asked, in their own words:\n` +
        compaction.userMessages.map((m) => `- ${m}`).join('\n')
      : ''
    const held = conversation.messages
      .slice(0, skipUntil + 1)
      .flatMap((m) => m.toolCalls ?? [])
      .filter((c) => files.has(c))
      .map((c) => `\n\nA file you made earlier: ${toolResult(c)}`)
      .join('')
    turns.push({
      role: 'system',
      content: `Summary of the earlier part of this conversation:\n\n${compaction.summary}${asked}${held}`
    })
  }

  // What a reply's tools returned, when they cannot be sent as calls. It goes
  // with the message after that reply and stays there, so it stays cached.
  let aside = ''
  for (const [index, m] of conversation.messages.entries()) {
    if (skipUntil >= 0 && index <= skipUntil) continue
    if (m.role === 'system') continue
    if (m.role === 'assistant' && m.toolCalls?.length) {
      const keepFull = recent.has(m.id)
      const calls = keepFull ? m.toolCalls : m.toolCalls.filter((c) => files.has(c))
      if (calls.length && calls.every((c) => declared.has(c.name))) {
        // One at a time: some templates refuse two calls in one turn.
        for (const c of calls) {
          turns.push({ role: 'assistant', content: '', toolCalls: sendableCalls([{ id: c.id, name: c.name, argumentsJson: c.argumentsJson }]) })
          turns.push({ role: 'tool', toolCallId: c.id, content: c.content || (c.summary ?? `${c.name} was used`) })
        }
        // Never empty: a user turn straight after a result is refused by some templates.
        turns.push({ role: 'assistant', content: m.content || (calls.at(-1)?.summary ?? 'Done.') })
        continue
      }
      if (calls.length) {
        aside = asideNote(calls, declared)
        turns.push({ role: 'assistant', content: m.content || 'Done.' })
        continue
      }
      // Older ones by their summary, and only for a tool that is still on.
      const note = m.toolCalls.filter((c) => declared.has(c.name)).map((c) => c.summary ?? `${c.name} was used`).join('\n\n')
      // Folded into the assistant's own turn, so the transcript stays a plain
      // alternation and no orphaned tool messages are sent.
      turns.push({ role: 'assistant', content: [note, m.content].filter(Boolean).join('\n\n') || 'Done.' })
      continue
    }
    // Only a message of another day than the last one sent says which.
    const today = m.role === 'user' && m.day && m.day !== day ? `[Today is ${m.day}.]` : ''
    const content = m.role === 'user' ? [m.content, aside, today].filter(Boolean).join('\n\n') : m.content
    if (m.role === 'user') aside = ''
    if (today) day = m.day
    turns.push({ role: m.role, content, ...(m.images?.length ? { images: m.images } : {}) })
  }
  return turns
}

/** What a call came back with, or the file it made. */
function toolResult(c: ToolCallView): string {
  const file = chatFile(c)
  return file ? `${file.name} holds:\n${file.content.trimEnd()}` : [c.summary ?? `${c.name} was used`, c.content].filter(Boolean).join('\n')
}

/** What the reply before got from its tools, told with the person's message. */
function asideNote(calls: readonly ToolCallView[], declared: ReadonlySet<string>): string {
  const off = [...new Set(calls.map((c) => c.name))].filter((name) => !declared.has(name))
  const instead = off.includes(CREATE_FILE) ? ' Put the text of a file in your reply, and do not say you made one.' : ''
  return (
    `[Lowerbeam: what your last reply used, in case this is about it. ${off.join(' and ')} cannot be used for this message. ` +
    `If it asks for that, say so in a few words, and never write as if you had done it.${instead}\n\n${calls.map(toolResult).join('\n\n')}]`
  )
}
