import type { ConversationView, ToolCallView } from '@shared/types.js'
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
  declared: ReadonlySet<string> = new Set()
): ChatTurn[] {
  const turns: ChatTurn[] = []
  const system = withMemoryPrompt(conversation.systemPrompt, notes)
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
  if (compaction && skipUntil >= 0) {
    // The user's words go in the same turn rather than as replayed user turns:
    // several user messages in a row with no replies between them is not a
    // shape every chat template accepts.
    const asked = compaction.userMessages.length
      ? `\n\nEarlier, the user asked, in their own words:\n` +
        compaction.userMessages.map((m) => `- ${m}`).join('\n')
      : ''
    turns.push({
      role: 'system',
      content: `Summary of the earlier part of this conversation:\n\n${compaction.summary}${asked}`
    })
  }

  // What the newest reply's tools returned, when they cannot be sent as calls.
  let aside = ''
  for (const [index, m] of conversation.messages.entries()) {
    if (skipUntil >= 0 && index <= skipUntil) continue
    if (m.role === 'system') continue
    if (m.role === 'assistant' && m.toolCalls?.length) {
      const keepFull = recent.has(m.id)
      if (keepFull && m.toolCalls.every((c) => declared.has(c.name))) {
        // One at a time: some templates refuse two calls in one turn.
        for (const c of m.toolCalls) {
          turns.push({ role: 'assistant', content: '', toolCalls: sendableCalls([{ id: c.id, name: c.name, argumentsJson: c.argumentsJson }]) })
          turns.push({ role: 'tool', toolCallId: c.id, content: c.content || (c.summary ?? `${c.name} was used`) })
        }
        // Never empty: a user turn straight after a result is refused by some templates.
        turns.push({ role: 'assistant', content: m.content || (m.toolCalls.at(-1)?.summary ?? 'Done.') })
        continue
      }
      if (keepFull) {
        aside = asideNote(m.toolCalls, declared)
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
    turns.push({ role: m.role, content: m.content, ...(m.images?.length ? { images: m.images } : {}) })
  }
  const last = turns.at(-1)
  if (aside && last?.role === 'user') turns[turns.length - 1] = { ...last, content: `${last.content}\n\n${aside}`.trim() }
  return turns
}

/** What the reply before got from its tools, told with the person's message. */
function asideNote(calls: readonly ToolCallView[], declared: ReadonlySet<string>): string {
  const got = calls.map((c) => {
    const file = chatFile(c)
    return file ? `${file.name} holds:\n${file.content.trimEnd()}` : [c.summary ?? `${c.name} was used`, c.content].filter(Boolean).join('\n')
  })
  const off = [...new Set(calls.map((c) => c.name))].filter((name) => !declared.has(name))
  const instead = off.includes(CREATE_FILE) ? ' Put the text of a file in your reply, and do not say you made one.' : ''
  return (
    `[Lowerbeam: what your last reply used, in case this is about it. ${off.join(' and ')} cannot be used for this message. ` +
    `If it asks for that, say so in a few words, and never write as if you had done it.${instead}\n\n${got.join('\n\n')}]`
  )
}
