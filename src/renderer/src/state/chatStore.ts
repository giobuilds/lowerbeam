import { create } from 'zustand'
import type {
  ChatMessageView,
  ChatSettingsView,
  ConversationSummaryView,
  ConversationView,
  ServerStatus
} from '@shared/types.js'
import { windowUsed, streamChat, type ChatTurn, type StreamedToolCall } from '@shared/chatClient.js'
import type { ServedModel, ToolCallView, ToolDefinition } from '@shared/types.js'
import { paced } from './paced.js'
import { currentServed, useServerStore } from './serverStore.js'
import {
  compactableMessages,
  PREEMPT_AT,
  projectedPromptTokens,
  sameOpening,
  shouldCompact,
  withMessages,
  withoutStaleSummary
} from '@context/compact.js'
import { compactConversation } from '@context/engine.js'
import { DEFAULT_OUTPUT, outputConstraint, type OutputSetting } from '@shared/structuredOutput.js'
import { projectConversation } from '@context/project.js'
import { chatDay } from '@shared/chatDay.js'
import { hasPassages } from '@shared/documents.js'
import { declinedMcpCall, isMcpTool, mcpDecisions } from '@shared/mcpConfirm.js'
import {
  declaredToolsForReply,
  mcpServerId,
  readableArguments,
  refusedToolCall,
  sendableCalls,
  serverToggleState,
  setServerTools,
  toggleToolName,
  toolsForNewChat
} from '@shared/chatTools.js'
import {
  HELD_THIS_STEP,
  SEARCH_CLOSED,
  SEARCH_FIRST,
  SEARCH_RATE_LIMITED,
  WEB_SEARCH,
  partitionSearches,
  searchFor,
  searchOpen,
  toolsForReplyRound,
  type SearchBudget
} from '@shared/searchBudget.js'
import {
  AUTO_SEARCH,
  AUTO_SEARCH_NOTE,
  AUTO_SEARCH_NOT_NEEDED,
  WEB_TOOLS,
  chosenTools,
  whySearch,
  withSearchMode,
  type SearchMode
} from '@shared/autoSearch.js'
import { inOrder } from '@shared/inOrder.js'
import { Stopped, untilStopped } from '@shared/stopped.js'
import { EMPTY_MEMORY_NOTES, type MemoryNotes } from '@shared/memoryNote.js'

const DEFAULT_SETTINGS: ChatSettingsView = {
  temperature: 0.8,
  topP: 0.95,
  topK: 40,
  minP: 0.05,
  repeatPenalty: 1.1,
  maxTokens: -1
}

/** One reply being made, from the moment it is asked for until it is saved. */
interface ActiveStream {
  abort: AbortController
  /** The assistant message being written into, once there is one. */
  messageId: string | null
  /** Settles when the reply is over and the chat is free for another. */
  done: Promise<void>
}

/**
 * How many rounds of tool use one message may take.
 *
 * A model that searches, reads a page, then searches again is behaving
 * reasonably. One that does it twenty times is stuck, and every round costs both
 * context and time. The last round is sent with no tools, so the reply ends
 * as an answer instead of another search.
 */
const MAX_TOOL_ROUNDS = 4


interface ChatState {
  conversations: ConversationSummaryView[]
  /**
   * Conversations held in memory: the visible one plus any still generating.
   * Generation must survive switching away, so a reply cannot live only in the
   * state of whichever chat happens to be on screen.
   */
  byId: Record<string, ConversationView>
  activeId: string | null
  /** Keyed by conversation id, so several chats can generate at once. */
  streams: Record<string, ActiveStream>
  /** Tools the model may call, and which of them are switched on. */
  availableTools: ToolDefinition[]
  /** Conversations currently being summarised, so the UI can say so. */
  compacting: Record<string, boolean>
  error: string | null
  /** Hard-capped notes sent at the start of every chat. */
  memoryNotes: MemoryNotes

  load: () => Promise<void>
  loadTools: () => Promise<void>
  loadMemoryNotes: () => Promise<void>
  setMemoryNotes: (notes: MemoryNotes) => void
  toggleTool: (name: string) => Promise<void>
  setSearchMode: (mode: SearchMode) => Promise<void>
  /** Turn every tool of one MCP server on or off for the active conversation. */
  toggleServer: (serverId: string) => Promise<void>
  open: (id: string) => Promise<void>
  create: () => Promise<void>
  remove: (id: string) => Promise<void>
  /** Let go of every chat, then run `erase`, which deletes them from disk. */
  forgetAll: <T>(erase: () => Promise<T>) => Promise<T>
  /** `search` has the model search the web before it answers, for this reply only. */
  send: (text: string, images?: string[], search?: boolean) => Promise<void>
  /** Summarise the oldest turns so the conversation keeps fitting. */
  compact: (conversationId?: string) => Promise<void>
  setAutoCompact: (enabled: boolean) => Promise<void>
  /** What replies in the active conversation must be: free text, a JSON schema, or a grammar. */
  setOutput: (patch: Partial<OutputSetting>) => Promise<void>
  /** Wait for a background compaction of this conversation, if one is running. */
  awaitCompaction: (conversationId: string) => Promise<void>
  stop: (conversationId?: string) => void
  stopAll: () => void
  flushInFlight: () => Promise<void>
  regenerate: () => Promise<void>
  /** Drop the last reply, stopping it if it is still being written, and answer again from a web search. */
  searchAndAnswer: () => Promise<void>
  editUserMessage: (id: string, content: string) => Promise<void>
  deleteMessage: (id: string) => Promise<void>
  setSystemPrompt: (text: string) => Promise<void>
  setSettings: (patch: Partial<ChatSettingsView>) => Promise<void>
  clearError: () => void
}

/** Title comes from the first user turn, mirroring how the built-in UI names chats. */
function deriveTitle(text: string): string {
  const clean = text.replace(/\s+/g, ' ').trim()
  if (!clean) return 'New chat'
  return clean.length > 48 ? `${clean.slice(0, 48)}…` : clean
}

const newId = (): string =>
  globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random().toString(16).slice(2)}`

export const useChatStore = create<ChatState>((set, get) => ({
  conversations: [],
  byId: {},
  activeId: null,
  streams: {},
  availableTools: [],
  compacting: {},
  error: null,
  memoryNotes: { ...EMPTY_MEMORY_NOTES },

  async loadTools() {
    const asked = ++toolsAsked
    try {
      const availableTools = await window.llama.tools.list()
      // Asked again and again while MCP servers start. An older answer can come in last.
      if (asked === toolsAsked) set({ availableTools })
    } catch {
      // Without tools the app simply cannot search; nothing else breaks.
    }
  },

  async toggleTool(name) {
    if (creating) await creating
    const conversation = activeConversation(get())
    if (!conversation) return
    // A reply already declared its tools. Changing them now would rewrite the
    // prompt prefix llama.cpp is caching for the rounds still to come.
    if (get().streams[conversation.id]) return
    const next = {
      ...conversation,
      tools: toggleToolName(conversation.tools ?? [], name)
    }
    put(set, get, next)
    await persist(next.id, set, get)
  },

  async setSearchMode(mode) {
    if (creating) await creating
    const conversation = activeConversation(get())
    if (!conversation || get().streams[conversation.id]) return
    const next = { ...conversation, tools: withSearchMode(conversation.tools ?? [], mode) }
    put(set, get, next)
    await persist(next.id, set, get)
  },

  async toggleServer(serverId) {
    if (creating) await creating
    const conversation = activeConversation(get())
    if (!conversation) return
    if (get().streams[conversation.id]) return
    const names = get()
      .availableTools.filter((tool) => mcpServerId(tool) === serverId)
      .map((tool) => tool.name)
    if (names.length === 0) return
    const on = conversation.tools ?? []
    const next = {
      ...conversation,
      tools: setServerTools(on, names, serverToggleState(on, names) !== 'on')
    }
    put(set, get, next)
    await persist(next.id, set, get)
  },

  async load() {
    // Before the tools are asked for, or a server that is ready in between is missed.
    watchMcpTools(get)
    const conversations = await window.llama.chat.list()
    set({ conversations })
    void get().loadTools()
    void get().loadMemoryNotes()
    if (!get().activeId && conversations[0]) await get().open(conversations[0].id)
  },

  async loadMemoryNotes() {
    try {
      set({ memoryNotes: await window.llama.settings.memory() })
    } catch {
      // A missing command leaves the empty notes, which inject nothing.
    }
  },

  setMemoryNotes(notes) {
    set({ memoryNotes: notes })
  },

  /** Switching chats never interrupts generation — the stream keeps running. */
  async open(id) {
    if (get().byId[id]) {
      set({ activeId: id, error: null })
      return
    }
    const loaded = await window.llama.chat.get(id)
    if (loaded) {
      // Opened twice, the first may have been written in already.
      const conversation = get().byId[id] ?? withoutStaleSummary(loaded)
      set({ byId: { ...get().byId, [id]: conversation }, activeId: id, error: null })
    }
  },

  create() {
    creating ??= (async () => {
      const created = await window.llama.chat.create('', toolsForNewChat(activeConversation(get())?.tools ?? []))
      set({ byId: { ...get().byId, [created.id]: created }, activeId: created.id, error: null })
      await refreshList(set)
    })().finally(() => {
      creating = null
    })
    return creating
  },

  async remove(id) {
    get().stop(id)
    inFlight.get(id)?.abort.abort()
    // Out of memory first, so nothing still finishing can save it again.
    const { [id]: _removed, ...rest } = get().byId
    set({ byId: rest })
    try {
      await inTurn(id, () => window.llama.chat.remove(id))
    } catch (err) {
      set({ error: `Could not delete the chat: ${(err as Error).message}` })
    }
    await refreshList(set)
    if (get().activeId === id) {
      set({ activeId: null })
      const next = get().conversations[0]
      if (next) await get().open(next.id)
      else await get().create()
    }
  },

  async forgetAll(erase) {
    get().stopAll()
    for (const { abort } of inFlight.values()) abort.abort()
    set({ conversations: [], byId: {}, activeId: null })
    await Promise.all([...fileTurns.keys()].map((id) => inTurn(id, async () => {})))
    try {
      return await erase()
    } finally {
      await refreshList(set)
    }
  },

  async send(text, images, search = false) {
    const trimmed = text.trim()
    // An image on its own is a valid message; the model is being asked to
    // describe it.
    if (!trimmed && !images?.length) return
    if (creating) await creating
    let conversation = activeConversation(get())
    if (!conversation) {
      await get().create()
      conversation = activeConversation(get())
      if (!conversation) return
    }
    if (get().streams[conversation.id]) return
    // A constraint that will not work is said before the message is sent, not
    // after the server has refused it.
    const output = outputConstraint(conversation.output)
    if (!output.ok) {
      set({ error: `The reply format is not usable: ${output.error}` })
      return
    }
    if (search) {
      const refused = await whyNoSearch(conversation)
      if (refused) {
        set({ error: refused })
        return
      }
      if (get().streams[conversation.id]) return
    }

    const userMessage: ChatMessageView = {
      id: newId(),
      role: 'user',
      content: trimmed,
      ...(images?.length ? { images } : {}),
      day: chatDay(),
      createdAt: Date.now()
    }
    const withUser: ConversationView = {
      ...conversation,
      title: conversation.messages.some((m) => m.role === 'user')
        ? conversation.title
        : deriveTitle(trimmed || 'Image'),
      messages: [...conversation.messages, userMessage]
    }
    await oneReply(withUser.id, set, get, async (signal) => {
      put(set, get, withUser)
      await untilStopped(persist(withUser.id, set, get), signal)

      // A background compaction may already be running from the last reply; its
      // result is exactly what this request needs, so wait for it rather than
      // sending an oversized prompt or starting a second one.
      await untilStopped(get().awaitCompaction(withUser.id), signal)

      // Still too full — a single turn can jump most of the window on its own —
      // so make room now, with the user waiting.
      const limit = currentServed()?.contextPerSlot ?? null
      const latest = get().byId[withUser.id]
      if (latest && shouldCompact(latest, trimmed, limit, get().memoryNotes)) {
        await untilStopped(get().compact(withUser.id), signal)
      }

      await runCompletion(withUser.id, set, get, signal, { search })
    })
  },

  /**
   * Replace the oldest turns with a summary of them.
   *
   * The messages stay in the transcript — only what is sent to the model
   * changes — so nothing the user wrote is lost by this.
   */
  async compact(conversationId) {
    const id = conversationId ?? get().activeId
    if (!id) return
    // A background run may already be doing this; joining it is what stops two
    // summaries racing to set different anchors on the same conversation.
    const running = inFlight.get(id)
    if (running) return running.run
    const abort = new AbortController()
    const run = compactNow(id, set, get, abort)
    inFlight.set(id, { run, abort })
    try {
      await run
    } finally {
      inFlight.delete(id)
    }
  },

  async setOutput(patch) {
    if (creating) await creating
    const conversation = activeConversation(get())
    if (!conversation) return
    const next = { ...conversation, output: { ...DEFAULT_OUTPUT, ...conversation.output, ...patch } }
    put(set, get, next)
    await persist(next.id, set, get)
  },

  async setAutoCompact(enabled) {
    if (creating) await creating
    const conversation = activeConversation(get())
    if (!conversation) return
    const next = { ...conversation, autoCompact: enabled }
    put(set, get, next)
    await persist(next.id, set, get)
  },

  async awaitCompaction(conversationId) {
    await inFlight.get(conversationId)?.run
  },

  stop(conversationId) {
    const id = conversationId ?? get().activeId
    if (!id) return
    const stream = get().streams[id]
    if (!stream) return
    stream.abort.abort()
    // The reply may be waiting for a summary, which keeps the model busy too.
    inFlight.get(id)?.abort.abort()
    // The stream's own finally-block clears the entry; doing it here too would
    // race with the completion writing its final state.
  },

  stopAll() {
    for (const stream of Object.values(get().streams)) stream.abort.abort()
  },

  /**
   * Replies are written to disk once they finish, so a quit mid-generation
   * would otherwise lose whatever had streamed so far. This flushes every
   * in-flight conversation as it stands.
   */
  async flushInFlight() {
    await Promise.all(Object.keys(get().streams).map((id) => persist(id, set, get)))
  },

  async regenerate() {
    const conversation = activeConversation(get())
    if (!conversation || get().streams[conversation.id]) return
    const messages = [...conversation.messages]
    while (messages.length && messages[messages.length - 1]!.role === 'assistant') messages.pop()
    if (!messages.length) return
    await oneReply(conversation.id, set, get, async (signal) => {
      put(set, get, withMessages(conversation, messages))
      await untilStopped(persist(conversation.id, set, get), signal)
      await runCompletion(conversation.id, set, get, signal)
    })
  },

  async searchAndAnswer() {
    const chatId = get().activeId
    const asked = activeConversation(get())
    if (!chatId || !asked) return
    // Said before anything is stopped or dropped.
    const refused = await whyNoSearch(asked)
    if (refused) {
      set({ error: refused })
      return
    }
    const replying = get().streams[chatId]
    get().stop(chatId)
    await replying?.done
    const conversation = get().byId[chatId]
    if (!conversation) return
    const messages = [...conversation.messages]
    while (messages.at(-1)?.role === 'assistant') messages.pop()
    if (messages.at(-1)?.role !== 'user') return
    await oneReply(chatId, set, get, async (signal) => {
      put(set, get, withMessages(conversation, messages))
      await untilStopped(persist(chatId, set, get), signal)
      await runCompletion(chatId, set, get, signal, { search: true })
    })
  },

  /**
   * Editing a user turn discards everything after it: the replies that followed
   * were answers to the old wording and would be misleading if kept.
   */
  async editUserMessage(id, content) {
    const chatId = get().activeId
    if (!chatId || !activeConversation(get())?.messages.some((m) => m.id === id)) return
    // The reply to the old wording ends, and lets go of the chat, before the
    // new one starts.
    const replying = get().streams[chatId]
    get().stop(chatId)
    await replying?.done
    const conversation = get().byId[chatId]
    const idx = conversation?.messages.findIndex((m) => m.id === id) ?? -1
    if (!conversation || idx < 0) return
    const messages = conversation.messages.slice(0, idx + 1)
    messages[idx] = { ...messages[idx]!, content, day: chatDay() }
    await oneReply(chatId, set, get, async (signal) => {
      put(set, get, withMessages(conversation, messages))
      await untilStopped(persist(chatId, set, get), signal)
      await runCompletion(chatId, set, get, signal)
    })
  },

  async deleteMessage(id) {
    const conversation = activeConversation(get())
    if (!conversation) return
    // Deleting the reply being written is asking for it to stop.
    if (get().streams[conversation.id]?.messageId === id) get().stop(conversation.id)
    put(set, get, withMessages(conversation, conversation.messages.filter((m) => m.id !== id)))
    await persist(conversation.id, set, get)
  },

  async setSystemPrompt(text) {
    if (creating) await creating
    const conversation = activeConversation(get())
    if (!conversation) return
    const next = { ...conversation, systemPrompt: text }
    put(set, get, next)
    await persist(next.id, set, get)
  },

  async setSettings(patch) {
    if (creating) await creating
    const conversation = activeConversation(get())
    if (!conversation) return
    const next = { ...conversation, settings: { ...conversation.settings, ...patch } }
    put(set, get, next)
    await persist(next.id, set, get)
  },

  clearError() {
    set({ error: null })
  }
}))

const isWebTool = (name: string): boolean => (WEB_TOOLS as readonly string[]).includes(name)

/**
 * What Auto decided for the last message: why to search, or `why: null` for
 * not to. Null when it could not decide, which leaves it to the model.
 */
async function autoSearch(
  conversation: ConversationView,
  server: { url: string; apiKey: string | null; model: string | null },
  model: ServedModel
): Promise<{ why: string | null } | null> {
  const last = conversation.messages.at(-1)
  const output = outputConstraint(conversation.output)
  if (last?.role !== 'user' || !model.supportsTools || (output.ok && output.constraint)) return null
  try {
    if ((await window.llama.network.get()).offline) return null
    return { why: await whySearch(last.content, (question, message) => window.llama.chat.ask({ ...server, question, message })) }
  } catch {
    return null
  }
}

/** Why a web search cannot be made for this chat now, or null when it can. */
async function whyNoSearch(conversation: ConversationView): Promise<string | null> {
  const output = outputConstraint(conversation.output)
  if (output.ok && output.constraint) return 'This chat has a reply format, and a model cannot search and keep to one. Turn the format off to search.'
  const model = currentServed()
  if (model?.state === 'loaded' && !model.supportsTools) return 'This model cannot use tools, so it cannot search the web.'
  const network = await window.llama.network.get().catch(() => null)
  return network?.offline ? 'Lowerbeam is offline, so it cannot search the web. Turn Offline off to search.' : null
}

/** Compactions currently running, keyed by conversation. */
const inFlight = new Map<string, { run: Promise<void>; abort: AbortController }>()

/** How long a summary may take. */
const COMPACTION_LIMIT_MS = 180_000

/** The new chat being made, so asking twice makes one. What is pressed or sent meanwhile is meant for it. */
let creating: Promise<void> | null = null

/** How often the tools were asked for. */
let toolsAsked = 0

/**
 * Hold a conversation for one reply, from before anything is awaited until the
 * reply is saved. A second one asked for meanwhile is not started: both would
 * write into the same messages. Stop ends `work` wherever it has got to.
 */
async function oneReply(
  id: string,
  set: Setter,
  get: Getter,
  work: (signal: AbortSignal) => Promise<void>
): Promise<void> {
  if (get().streams[id]) return
  const abort = new AbortController()
  let finish = (): void => {}
  const done = new Promise<void>((resolve) => {
    finish = resolve
  })
  set({ streams: { ...get().streams, [id]: { abort, messageId: null, done } } })
  try {
    await work(abort.signal)
  } catch (err) {
    if (!(err instanceof Stopped)) throw err
  } finally {
    if (get().streams[id]?.abort === abort) {
      const { [id]: _done, ...rest } = get().streams
      set({ streams: rest })
    }
    finish()
  }
  // The reply is on screen and nobody is waiting: this is the moment to make
  // room for the next one. Deliberately not awaited — the next send joins it.
  if (!abort.signal.aborted) maybeCompactAhead(id, get)
}

/** Note which message the running reply is written into, or that there is none. */
function writingInto(id: string, messageId: string | null, set: Setter, get: Getter): void {
  const stream = get().streams[id]
  if (stream) set({ streams: { ...get().streams, [id]: { ...stream, messageId } } })
}

/** Reload the tool list when an MCP server starts, stops or changes its tools. */
let watchingMcp = false
function watchMcpTools(get: Getter): void {
  if (watchingMcp) return
  watchingMcp = true
  window.llama.mcp.onChanged(() => {
    void get().loadTools()
  })
}

async function compactNow(id: string, set: Setter, get: Getter, abort: AbortController): Promise<void> {
  {
    const conversation = get().byId[id]
    const status = useServerStore.getState().status
    if (!conversation || !status || status.phase !== 'ready' || !status.port) return

    const served = currentServed()
    const limit = served?.contextPerSlot ?? null
    const older = compactableMessages(conversation, limit)
    if (older.length === 0) return

    set({ compacting: { ...get().compacting, [id]: true } })
    let tooSlow = false
    const timer = setTimeout(() => {
      tooSlow = true
      abort.abort()
    }, COMPACTION_LIMIT_MS)
    try {
      // The same record the harness scores. Notes from an earlier compaction
      // go back into the transcript and the scan, and the new record replaces
      // them, so a long chat does not append forever.
      const compaction = await compactConversation(
        conversation,
        { url: `http://127.0.0.1:${status.port}`, apiKey: status.apiKey, model: served?.id },
        limit,
        abort.signal
      )
      if (!compaction || abort.signal.aborted) return
      const current = get().byId[id]
      if (!current) return
      // Written from messages that were deleted or edited meanwhile, it would
      // bring back what they said.
      const covered = conversation.messages.findIndex((m) => m.id === compaction.throughMessageId) + 1
      if (current.compaction?.at !== conversation.compaction?.at) return
      if (!sameOpening(conversation.messages, current.messages, covered)) return
      put(set, get, { ...current, compaction })
      await persist(id, set, get)
    } catch (err) {
      // A failed summary is not a failed conversation: say so and carry on,
      // since the request that follows may still fit. A stopped one is neither.
      if (!abort.signal.aborted) set({ error: `Could not compact this chat: ${(err as Error).message}` })
    } finally {
      clearTimeout(timer)
      if (tooSlow) set({ error: 'Could not compact this chat: the summary took too long.' })
      const { [id]: _done, ...rest } = get().compacting
      set({ compacting: rest })
    }
  }
}

/**
 * Turn a stored conversation into the messages sent to the model.
 *
 * Tool output older than the most recent turn is replaced by its one-line
 * summary. The model has already answered from the full text; re-sending it on
 * every later message would fill the context with pages nobody is reading.
 */

/**
 * The one failure compaction cannot fix: a window too small for a single
 * exchange. Naming the two settings that change it beats repeating the
 * server's own "try increasing it".
 */
function contextTooSmall(limit: number | null): string {
  const size = limit ? `${limit.toLocaleString()} tokens` : 'this window'
  return (
    `Even after summarising, this conversation does not fit in ${size}. ` +
    'Open the model under Models and give it a longer context, or fewer chats at ' +
    'once: they share the context, so with 4 of them each has a quarter of it.'
  )
}

/** Recorded for a tool the reply never got to, or did not wait for. */
const STOPPED_BEFORE = { ok: false, summary: 'Not run', content: 'The reply was stopped before this ran.' }
const STOPPED_DURING = {
  ok: false,
  summary: 'Stopped',
  content: 'The reply was stopped while this was running. It may still have finished.'
}

/** Arguments come from model output, so a malformed object is handled, not thrown. */
async function runToolCall(
  call: StreamedToolCall,
  confirmed = false
): Promise<{ ok: boolean; summary: string; content: string; sources?: ToolCallView['sources'] }> {
  if (!readableArguments(call.argumentsJson)) {
    return {
      ok: false,
      summary: `${call.name}: arguments could not be read`,
      content: 'The arguments were not valid JSON, or the reply was cut off before they ended. Try the call again with shorter arguments.'
    }
  }
  const args = JSON.parse(call.argumentsJson.trim() || '{}') as Record<string, unknown>
  try {
    return await window.llama.tools.run(call.name, args, confirmed)
  } catch (err) {
    return { ok: false, summary: `${call.name} failed`, content: (err as Error).message }
  }
}

type Setter = (partial: Partial<ChatState>) => void
type Getter = () => ChatState

/** The conversation currently on screen, if any. */
export function activeConversation(state: ChatState): ConversationView | null {
  return state.activeId ? (state.byId[state.activeId] ?? null) : null
}

/** Is this conversation generating right now? */
export function isStreaming(state: ChatState, conversationId: string): boolean {
  return Boolean(state.streams[conversationId])
}

function put(set: Setter, get: Getter, conversation: ConversationView): void {
  set({ byId: { ...get().byId, [conversation.id]: conversation } })
}

/** The work under way on each chat's file, one piece at a time. */
const fileTurns = new Map<string, ReturnType<typeof inOrder>>()
function inTurn<T>(id: string, task: () => Promise<T>): Promise<T> {
  const turn = fileTurns.get(id) ?? inOrder()
  fileTurns.set(id, turn)
  return turn(task)
}

/**
 * Save a conversation as it stands when its turn comes, not as it stood when
 * the save was asked for. What comes back replaces the one in memory only if
 * nothing changed it meanwhile. A chat no longer in memory was deleted, and
 * saving it would bring it back.
 */
function persist(id: string, set: Setter, get: Getter): Promise<void> {
  return inTurn(id, async () => {
    const conversation = get().byId[id]
    if (!conversation) return
    try {
      const saved = await window.llama.chat.save(conversation)
      const current = get().byId[id]
      if (current) put(set, get, current === conversation ? saved : { ...current, updatedAt: saved.updatedAt })
      await refreshList(set)
    } catch (err) {
      set({ error: `Could not save: ${(err as Error).message}` })
    }
  })
}

/** Reload the sidebar. Only the latest answer counts, whatever order they come in. */
let listAsked = 0
async function refreshList(set: Setter): Promise<void> {
  const asked = ++listAsked
  const conversations = await window.llama.chat.list()
  if (asked === listAsked) set({ conversations })
}

/**
 * Streams one assistant reply into a conversation, addressed by id rather than
 * by "whatever is active" — the user may switch away mid-generation, and the
 * tokens still belong to the conversation that asked for them.
 *
 * Deltas are applied to memory as they arrive and written to disk once at the
 * end; persisting per token would be thousands of writes per reply.
 */
async function runCompletion(
  conversationId: string,
  set: Setter,
  get: Getter,
  signal: AbortSignal,
  {
    afterCompaction = false,
    search = false
  }: {
    /** Set on the retry that follows a compaction, so a failure cannot loop. */
    afterCompaction?: boolean
    /** The person asked for a web search before the answer. */
    search?: boolean
  } = {}
): Promise<void> {
  const asked = get().byId[conversationId]
  if (!asked) return
  // Taken before any await, so a toggle or a newly ready MCP server cannot
  // change what this reply declares after it has started.
  const declaredChosen = chosenTools(asked.tools ?? [])
  const onAuto = !search && (asked.tools ?? []).includes(AUTO_SEARCH)
  if (search && !declaredChosen.includes(WEB_SEARCH)) declaredChosen.push(WEB_SEARCH)
  const declaredAvailable = get().availableTools

  const before = useServerStore.getState().status
  if (!before || before.phase !== 'ready' || !before.port) {
    set({ error: 'Start a model first.' })
    return
  }
  // The model this reply comes from. A router loads it first if it has to,
  // so its window and tools are known before anything is sent.
  let served: ServedModel
  let status: ServerStatus
  let port: number
  try {
    set({ error: null })
    served = await untilStopped(window.llama.server.ensureModel(useServerStore.getState().activeModel), signal)
    // Auto speculation can relaunch the server when switching from Coding.
    // The status captured before ensureModel may name its old port/key.
    status = await untilStopped(window.llama.server.status(), signal)
    if (status.phase !== 'ready' || !status.port) throw new Error('The model stopped before the chat could start.')
    port = status.port
  } catch (err) {
    if (err instanceof Stopped) throw err
    set({ error: (err as Error).message })
    return
  }
  // Before the chat takes its place in the server, since a question takes one too.
  const auto = onAuto ? await untilStopped(autoSearch(asked, { url: `http://127.0.0.1:${port}`, apiKey: status.apiKey, model: served.id }, served), signal) : null
  // Its place in the server: the slot that still holds it, or one its saved
  // state was put back into (src/main/slots.ts). One-model servers only.
  const placed = status.router
    ? null
    : await untilStopped(slotWork(() => window.llama.slots.prepare(conversationId)).catch(() => null), signal)
  // With one slot, Auto's question has just taken it, and the server put the
  // chat aside in memory. It looks there only for a request that names no slot.
  const pushedOut = auto !== null && status.config?.parallel === 1
  const baseUrl = { url: `http://127.0.0.1:${port}`, apiKey: status.apiKey, model: served.id, slot: pushedOut ? null : (placed?.slot ?? null) }
  await untilStopped(get().loadMemoryNotes(), signal)
  // Loading the model can take a while, and the chat may have changed since:
  // a message deleted, the system prompt rewritten, the question itself gone.
  const conversation = get().byId[conversationId]
  if (conversation?.messages.at(-1)?.role !== 'user') return
  // Checked here too, since a regenerate reaches this without passing send().
  // llama.cpp does not decode under a grammar and offer tools in one request,
  // so a constrained reply is asked for without them.
  const checked = outputConstraint(conversation.output)
  if (!checked.ok) {
    set({ error: `The reply format is not usable: ${checked.error}` })
    return
  }
  const constraint = checked.constraint

  // Only the tools the user switched on are declared, because every definition
  // is sent with every request whether or not it is used. The list is taken
  // from this conversation, not whichever chat is on screen, and kept for
  // every round of the reply so the prompt prefix stays cacheable.
  const enabled = declaredToolsForReply(declaredAvailable, declaredChosen, Boolean(constraint), served.supportsTools)
  const turns = projectConversation(conversation, get().memoryNotes, new Set(enabled.map((t) => t.name)), served.contextPerSlot)
  const question = turns.at(-1)
  // At the end, so everything before it is still in the server's cache.
  const note = search ? SEARCH_FIRST : auto?.why ? AUTO_SEARCH_NOTE : null
  if (note && question) turns[turns.length - 1] = { ...question, content: `${question.content}\n\n${note}`.trim() }

  const reply: ChatMessageView = {
    id: newId(),
    role: 'assistant',
    content: '',
    createdAt: Date.now()
  }

  put(set, get, { ...conversation, messages: [...conversation.messages, reply] })
  writingInto(conversationId, reply.id, set, get)
  set({ error: null })

  let content = ''
  let reasoning = ''
  // Since when it thinks, and how long it did before.
  let thinks: number | null = null
  let thoughtMs = 0
  const thought = (): void => {
    if (thinks !== null) thoughtMs += Math.max(1, Date.now() - thinks)
    thinks = null
  }
  // The prompt was already too long to send at all — a different failure from
  // a reply that runs out of room part way through, and a recoverable one.
  let promptTooLong = false
  const toolCalls: ToolCallView[] = []
  const apply = (patch: Partial<ChatMessageView>): void => {
    const current = get().byId[conversationId]
    if (!current) return
    put(set, get, {
      ...current,
      messages: current.messages.map((m) => (m.id === reply.id ? { ...m, ...patch } : m))
    })
  }

  // What has arrived in this round. The last round's words stay until this one has its own.
  const show = paced(() => apply({ ...(content ? { content } : {}), ...(reasoning ? { reasoning } : {}), ...(thoughtMs ? { thoughtMs } : {}) }))

  const toolSpec = enabled.map((t) => ({
    type: 'function',
    function: { name: t.name, description: t.description, parameters: t.parameters }
  }))
  const budget: SearchBudget = { used: 0, limited: false }

  for (let round = 0; round <= MAX_TOOL_ROUNDS; round++) {
    let requested: StreamedToolCall[] = []
    let failed = false
    let cutOff = false
    const starting: ToolCallView[] = []
    // The round that used to stop with an error is one more generation,
    // with nothing to call, so the person gets an answer from what came back.
    // Search budget is enforced when a call arrives, not by dropping
    // web_search from this list: a changed tool list invalidates llama.cpp's
    // prompt cache and the next round re-reads the whole prompt.
    const forceAnswer = round === MAX_TOOL_ROUNDS
    const roundSpec = toolsForReplyRound(toolSpec, forceAnswer)

    await streamChat(
      baseUrl,
      turns,
      conversation.settings ?? DEFAULT_SETTINGS,
      signal,
      {
        onDelta: (text) => {
          thought()
          content += text
          show.soon()
        },
        onReasoning: (text) => {
          thinks ??= Date.now()
          reasoning += text
          show.soon()
        },
        // Shown from its first word: a long file is a while in the writing.
        onToolStart: (name) => {
          thought()
          show.now()
          starting.push({ id: `starting-${round}-${starting.length}`, name, argumentsJson: '' })
          apply({ toolCalls: [...toolCalls, ...starting] })
        },
        onDone: ({ tokensPerSecond, model, toolCalls: calls, usage, finishReason }) => {
          thought()
          show.now()
          requested = calls.filter((c) => c.name)
          if (starting.length) apply({ toolCalls: [...toolCalls] })
          // The first reply after a restore says whether it helped.
          if (round === 0 && placed?.restored && usage) void window.llama.slots.report(conversationId, usage.cacheTokens).catch(() => {})
          // "length" with no max_tokens of our own means the window filled:
          // the reply is unfinished, and saying so is the difference between
          // a bug and a limit.
          cutOff = finishReason === 'length'
          const capped = (conversation.settings ?? DEFAULT_SETTINGS).maxTokens > 0
          apply({
            content,
            reasoning: reasoning || undefined,
            thoughtMs: thoughtMs || undefined,
            tokensPerSecond: tokensPerSecond ?? undefined,
            model: model ?? undefined,
            usage: usage ?? undefined,
            ranOutOfContext: (!capped && finishReason === 'length') || undefined,
            stopped: signal.aborted || undefined
          })
        },
        onError: (message) => {
          thought()
          show.now()
          failed = true
          if (starting.length) apply({ toolCalls: [...toolCalls] })
          promptTooLong = /exceed(s|_)?.{0,20}context size/i.test(message)
          if (promptTooLong && !afterCompaction) return
          apply({ content, error: message })
          set({ error: message })
        }
      },
      roundSpec.length > 0 ? roundSpec : undefined,
      constraint
    )
    show.now()

    // It answered anyway. The person asked for a search, so one is made for it.
    const query = searchFor(conversation.messages.at(-1)?.content ?? '')
    if (search && round === 0 && !failed && !cutOff && !signal.aborted && !requested.length && query) {
      requested = [{ id: `search-${reply.id}`, name: WEB_SEARCH, argumentsJson: JSON.stringify({ query }) }]
      content = ''
      apply({ content })
    }

    if (failed || signal.aborted || requested.length === 0 || forceAnswer) break

    // Show the calls before running them, so a slow search is visible. A model
    // may use an id again in a later round, so a call is matched to its entry
    // by place.
    const entries = requested.map((call): ToolCallView => ({
      id: call.id,
      name: call.name,
      argumentsJson: call.argumentsJson,
      ...(round === 0 && auto?.why && isWebTool(call.name) ? { reason: auto.why } : {})
    }))
    toolCalls.push(...entries)
    apply({ toolCalls: [...toolCalls] })

    turns.push({ role: 'assistant', content, toolCalls: sendableCalls(requested) })

    // Only what this round offered may run, whatever the model asks for.
    const offered = new Set(roundSpec.map((spec) => spec.function.name))
    const open = searchOpen(budget)
    const { send, held } = partitionSearches(requested.filter((call) => offered.has(call.name)), open)
    const heldNote = open ? HELD_THIS_STEP : SEARCH_CLOSED

    for (const [i, call] of requested.entries()) {
      const entry = entries[i]!
      const answer = async (): Promise<Awaited<ReturnType<typeof runToolCall>>> => {
        if (signal.aborted) return STOPPED_BEFORE
        if (!offered.has(call.name)) return refusedToolCall(call.name)
        if (auto && !auto.why && isWebTool(call.name)) return AUTO_SEARCH_NOT_NEEDED
        if (held.includes(call)) return heldNote
        let confirmed = false
        const messages = get().byId[conversationId]?.messages ?? []
        if (isMcpTool(call.name, get().availableTools) || (isWebTool(call.name) && hasPassages(messages))) {
          entry.awaiting = true
          apply({ toolCalls: [...toolCalls] })
          confirmed = await mcpDecisions.ask(call.id, signal)
          entry.awaiting = false
          if (signal.aborted) return STOPPED_BEFORE
          if (!confirmed) return declinedMcpCall(call.name)
        }
        try {
          const result = await untilStopped(runToolCall(call, confirmed), signal)
          if (call === send) {
            budget.used += 1
            if (result.summary === SEARCH_RATE_LIMITED) budget.limited = true
          }
          return result
        } catch (err) {
          if (err instanceof Stopped) return STOPPED_DURING
          throw err
        }
      }
      const result = await answer()
      entry.summary = result.summary
      entry.ok = result.ok
      entry.sources = result.sources
      entry.content = result.content
      entry.approxTokens = Math.ceil(result.content.length / 4)
      apply({ toolCalls: [...toolCalls] })
      turns.push({ role: 'tool', toolCallId: call.id, content: result.content })
    }
    if (signal.aborted) {
      apply({ stopped: true })
      break
    }

    // The next round continues the same reply rather than starting a new one.
    content = ''
    reasoning = ''
  }

  if (promptTooLong && !afterCompaction) {
    // Drop the stub reply, summarise what will not fit, and ask again once.
    const before = get().byId[conversationId]
    if (before) {
      put(set, get, { ...before, messages: before.messages.filter((m) => m.id !== reply.id) })
    }
    writingInto(conversationId, null, set, get)
    await untilStopped(get().compact(conversationId), signal)
    if (get().byId[conversationId]?.compaction) {
      return runCompletion(conversationId, set, get, signal, { afterCompaction: true, search })
    }
    set({ error: contextTooSmall(currentServed()?.contextPerSlot ?? null) })
    return
  }

  const finished = get().byId[conversationId]
  if (!finished) return

  // Stopping before the first token leaves an empty assistant bubble, which
  // reads as the model having answered with nothing. Drop it instead.
  const produced = finished.messages.find((m) => m.id === reply.id)
  const isEmpty =
    produced &&
    !produced.content.trim() &&
    !produced.reasoning?.trim() &&
    !produced.error &&
    !(produced.toolCalls && produced.toolCalls.length > 0)
  if (isEmpty) put(set, get, { ...finished, messages: finished.messages.filter((m) => m.id !== reply.id) })

  await persist(conversationId, set, get)
}

/**
 * Start summarising before the window is tight enough to matter.
 *
 * Compaction takes about as long as a short reply, and doing it here spends
 * that time while the reply that triggered it is still being read rather than
 * in front of the next question.
 */
function maybeCompactAhead(conversationId: string, get: Getter): void {
  const conversation = get().byId[conversationId]
  const limit = currentServed()?.contextPerSlot ?? null
  if (!conversation?.autoCompact || !limit) return
  if (compactableMessages(conversation, limit).length === 0) return
  if (projectedPromptTokens(conversation, '', get().memoryNotes) <= limit * PREEMPT_AT) return
  void get().compact(conversationId)
}

/**
 * Leaving a long chat — opening another, starting a new one, deleting —
 * keeps its place in the server: its slot is saved, to be put back when it
 * is next used and its slot has gone to another chat. Not while it is still
 * replying: the slot is busy, and the reply is not finished.
 *
 * Saving and placing go through the server one at a time, in the order asked:
 * a chat sent to straight after leaving a long one would otherwise take its
 * slot before the save, and the save would find the slot gone.
 */
const slotWork = inOrder()

useChatStore.subscribe((state, previous) => {
  const leaving = previous.activeId
  if (!leaving || leaving === state.activeId || state.streams[leaving]) return
  const last = [...(state.byId[leaving]?.messages ?? [])].reverse().find((m) => m.usage)
  const tokens = last?.usage ? windowUsed({ ...last.usage, cacheTokens: last.usage.cacheTokens ?? 0 }) : null
  if (tokens != null) void slotWork(() => window.llama.slots.leave(leaving, tokens)).catch(() => {})
})
