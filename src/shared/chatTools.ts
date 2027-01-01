/**
 * Which tools a chat declares, grouped so a whole MCP server can be switched
 * at once.
 *
 * Every enabled definition is sent with every message, whether the model uses
 * it or not. Grouping by server is how a conversation drops a pile of unused
 * tools without turning them off one by one. The declared list for a reply is
 * taken once, at the start, so a later toggle cannot change the prompt prefix
 * llama.cpp is caching.
 */

import type { McpPlace, McpServerConfig, ToolDefinition } from './types.js'
import type { StreamedToolCall } from './chatClient.js'
import { CREATE_FILE } from './chatFiles.js'

export const CALCULATE = 'calculate'
export const DATE_TIME = 'date_time'

/** On in a new chat without anyone asking: they reach neither the network nor the disk. */
const FROM_THE_START: readonly string[] = [CREATE_FILE, CALCULATE, DATE_TIME]

export type ServerToggleState = 'on' | 'off' | 'mixed'

export interface ChatToolGroup {
  builtin: ToolDefinition[]
  servers: Array<{ id: string; tools: ToolDefinition[] }>
}

/** The MCP server a tool belongs to, from the `server__tool` name prefix. */
export function mcpServerId(tool: Pick<ToolDefinition, 'name' | 'source'>): string | null {
  if (tool.source === 'builtin') return null
  const at = tool.name.indexOf('__')
  if (at > 0) return tool.name.slice(0, at)
  return tool.source === 'mcp' ? tool.name : null
}

/** Built-in tools first, then each MCP server in the order its tools appear. */
export function groupChatTools(tools: readonly ToolDefinition[]): ChatToolGroup {
  const builtin: ToolDefinition[] = []
  const servers: Array<{ id: string; tools: ToolDefinition[] }> = []
  const index = new Map<string, number>()
  for (const tool of tools) {
    const id = mcpServerId(tool)
    if (!id) {
      builtin.push(tool)
      continue
    }
    const at = index.get(id)
    if (at === undefined) {
      index.set(id, servers.length)
      servers.push({ id, tools: [tool] })
    } else {
      servers[at]!.tools.push(tool)
    }
  }
  return { builtin, servers }
}

/** Roughly four characters to a token, over the JSON actually sent. */
export function toolTokenCost(tool: ToolDefinition): number {
  return Math.ceil(JSON.stringify(tool).length / 4)
}

export function enabledToolCost(tools: readonly ToolDefinition[], enabled: readonly string[]): number {
  return tools
    .filter((tool) => enabled.includes(tool.name))
    .reduce((total, tool) => total + toolTokenCost(tool), 0)
}

export function toggleToolName(enabled: readonly string[], name: string): string[] {
  return enabled.includes(name) ? enabled.filter((item) => item !== name) : [...enabled, name]
}

export function serverToggleState(enabled: readonly string[], serverToolNames: readonly string[]): ServerToggleState {
  if (serverToolNames.length === 0) return 'off'
  let on = 0
  for (const name of serverToolNames) {
    if (enabled.includes(name)) on += 1
  }
  if (on === 0) return 'off'
  if (on === serverToolNames.length) return 'on'
  return 'mixed'
}

/** Turn every tool of one server on or off, leaving every other tool as it was. */
export function setServerTools(
  enabled: readonly string[],
  serverToolNames: readonly string[],
  on: boolean
): string[] {
  if (!on) return enabled.filter((name) => !serverToolNames.includes(name))
  const next = [...enabled]
  for (const name of serverToolNames) {
    if (!next.includes(name)) next.push(name)
  }
  return next
}

/** A server's settings with its tools offered in one place more, or one fewer. */
export function withServerPlace(config: McpServerConfig, place: McpPlace, on: boolean): McpServerConfig {
  const others = (config.offeredIn ?? ['chat']).filter((other) => other !== place)
  return { ...config, offeredIn: on ? [...others, place] : others }
}

/** A server's settings with one of its tools switched on or off for every chat. */
export function withServerTool(config: McpServerConfig, name: string, on: boolean): McpServerConfig {
  const others = (config.toolsOff ?? []).filter((off) => off !== name)
  return { ...config, toolsOff: on ? others : [...others, name] }
}

/** Whether the person is asked before a call in Work, and why. `reaches_out` in mcp.rs is what decides. Chat always asks. */
export function serverAsks({ offeredIn = ['chat'], sandbox }: McpServerConfig): { first: boolean; why: string } {
  if (!offeredIn.some((place) => place !== 'chat')) return { first: true, why: 'You are asked before each call' }
  if (!sandbox) return { first: true, why: 'You are asked before each call, since it runs outside the sandbox' }
  if (sandbox.internet || sandbox.folders.some((folder) => folder.write)) return { first: true, why: 'You are asked before each call, since it has internet or a folder it can change' }
  return { first: false, why: 'Chat asks before each call. Work does not: without internet and with folders it only reads, nothing can leave the sandbox.' }
}

/**
 * The tools a reply will declare. A constrained reply gets none: llama.cpp
 * does not decode under a grammar and offer tools in one request. Some tools are
 * on without anyone asking, so a model whose template has no tools is not
 * offered those: llama.cpp would force its replies into a format of its own.
 */
export function declaredToolsForReply(
  available: readonly ToolDefinition[],
  chosen: readonly string[],
  constrained: boolean,
  modelCallsTools = true
): ToolDefinition[] {
  if (constrained) return []
  return available.filter((tool) => chosen.includes(tool.name) && (modelCallsTools || !FROM_THE_START.includes(tool.name)))
}

/**
 * The tools a new chat starts with: those of the chat it was opened from, and
 * the ones that are on from the start. A chat that is there already keeps its own.
 */
export function toolsForNewChat(from: readonly string[]): string[] {
  return [...from, ...FROM_THE_START.filter((name) => !from.includes(name))]
}

/** Whether a call's arguments are the object they should be. A reply cut off mid-call leaves half of one. */
export function readableArguments(argumentsJson: string): boolean {
  if (!argumentsJson.trim()) return true
  try {
    const value: unknown = JSON.parse(argumentsJson)
    return typeof value === 'object' && value !== null && !Array.isArray(value)
  } catch {
    return false
  }
}

/** Calls as the server can take them back: it refuses a whole conversation over one broken call. */
export function sendableCalls(calls: readonly StreamedToolCall[]): StreamedToolCall[] {
  return calls.map((call) => (call.argumentsJson.trim() && readableArguments(call.argumentsJson) ? call : { ...call, argumentsJson: '{}' }))
}

/**
 * What the model is told when it calls a tool this round did not offer. Not
 * declaring a tool does not stop a model from asking for it.
 */
export function refusedToolCall(name: string): { ok: false; summary: string; content: string } {
  return {
    ok: false,
    summary: 'Not run',
    content: `${name} is not switched on for this reply, so it was not run. Answer without it.`
  }
}
