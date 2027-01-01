import assert from 'node:assert/strict'
import type { McpServerConfig, ToolDefinition } from '../../src/shared/types.js'
import {
  declaredToolsForReply,
  enabledToolCost,
  groupChatTools,
  mcpServerId,
  serverToggleState,
  setServerTools,
  toggleToolName,
  toolTokenCost,
  withServerPlace,
  withServerTool,
  serverAsks
} from '../../src/shared/chatTools.js'

let n = 0
const ok = (label: string) => {
  n += 1
  console.log('  ok', label)
}

const tool = (
  name: string,
  extra: Partial<ToolDefinition> = {}
): ToolDefinition => ({
  name,
  label: extra.label ?? name,
  source: extra.source ?? (name.includes('__') ? 'mcp' : 'builtin'),
  description: extra.description ?? `${name} description`,
  parameters: extra.parameters ?? { type: 'object', properties: {} }
})

const search = tool('web_search', { source: 'builtin', label: 'Web search' })
const page = tool('fetch_page', { source: 'builtin', label: 'Read a page' })
const notesList = tool('notes__list', { label: 'list' })
const notesRead = tool('notes__read', { label: 'read' })
const gitStatus = tool('git__status', { label: 'status' })
const gitDiff = tool('git__diff', { label: 'diff' })
const all = [search, page, notesList, notesRead, gitStatus, gitDiff]

console.log('MCP tools group by the server that offered them')
{
  assert.equal(mcpServerId(search), null)
  assert.equal(mcpServerId(notesList), 'notes')
  assert.equal(mcpServerId({ name: 'git__diff', source: 'mcp' }), 'git')
  ok('a built-in tool has no server, and an MCP name yields the prefix')

  const grouped = groupChatTools(all)
  assert.deepEqual(grouped.builtin.map((t) => t.name), ['web_search', 'fetch_page'])
  assert.deepEqual(grouped.servers.map((s) => s.id), ['notes', 'git'])
  assert.deepEqual(grouped.servers[0]!.tools.map((t) => t.name), ['notes__list', 'notes__read'])
  assert.deepEqual(grouped.servers[1]!.tools.map((t) => t.name), ['git__status', 'git__diff'])
  ok('built-in tools stay separate, and each server keeps its own tools')
}

console.log('\na server switch turns every tool of that server on or off')
{
  const notes = ['notes__list', 'notes__read']
  let enabled = ['web_search']
  enabled = setServerTools(enabled, notes, true)
  assert.deepEqual(enabled, ['web_search', 'notes__list', 'notes__read'])
  assert.equal(serverToggleState(enabled, notes), 'on')
  ok('turning a server on enables every one of its tools')

  enabled = toggleToolName(enabled, 'notes__read')
  assert.equal(serverToggleState(enabled, notes), 'mixed')
  ok('turning one tool off leaves the server mixed')

  enabled = setServerTools(enabled, notes, true)
  assert.equal(serverToggleState(enabled, notes), 'on')
  ok('turning a mixed server on fills in the tools that were off')

  enabled = setServerTools(enabled, notes, false)
  assert.deepEqual(enabled, ['web_search'])
  assert.equal(serverToggleState(enabled, notes), 'off')
  assert.equal(serverToggleState(enabled, ['git__status', 'git__diff']), 'off')
  ok('turning a server off drops only that server, and leaves built-in tools alone')
}

console.log('\nthe token readout follows the tools that are actually enabled')
{
  const allOn = all.map((t) => t.name)
  const notesOff = setServerTools(allOn, ['notes__list', 'notes__read'], false)
  const full = enabledToolCost(all, allOn)
  const withoutNotes = enabledToolCost(all, notesOff)
  const notesCost = toolTokenCost(notesList) + toolTokenCost(notesRead)
  assert.equal(full - withoutNotes, notesCost)
  assert.ok(withoutNotes < full)
  ok('turning a server off subtracts that server from the per-message cost')

  const none = enabledToolCost(all, [])
  assert.equal(none, 0)
  ok('no enabled tools means no tool tokens')
}

console.log('\na reply declares only the tools chosen for that conversation')
{
  const chosen = ['web_search', 'notes__list']
  const declared = declaredToolsForReply(all, chosen, false)
  assert.deepEqual(declared.map((t) => t.name), ['web_search', 'notes__list'])
  ok('tools that are switched off are not declared')

  const snapshot = declaredToolsForReply(all, chosen, false).map((t) => t.name)
  const later = setServerTools(chosen, ['notes__list', 'notes__read'], false)
  assert.deepEqual(declaredToolsForReply(all, later, false).map((t) => t.name), ['web_search'])
  assert.deepEqual(snapshot, ['web_search', 'notes__list'])
  ok('a snapshot taken at the start of a reply is unchanged by a later toggle')

  assert.deepEqual(declaredToolsForReply(all, chosen, true), [])
  ok('a constrained reply declares no tools')
}

console.log('A tool of a server is switched off for every chat, and on again')
{
  const server: McpServerConfig = { id: 'notes', name: 'Notes', command: 'notes', args: [], enabled: true }
  const off = withServerTool(withServerTool(server, 'write', false), 'write', false)
  assert.deepEqual(off, { ...server, toolsOff: ['write'] })
  assert.deepEqual(withServerTool(withServerTool(off, 'read', false), 'write', true).toolsOff, ['read'])
  ok('the other tools and settings stay as they were')
}

console.log('A server is offered in Chat until something else is chosen')
{
  const server: McpServerConfig = { id: 'notes', name: 'Notes', command: 'notes', args: [], enabled: true }
  assert.deepEqual(withServerPlace(server, 'ask', true).offeredIn, ['chat', 'ask'])
  assert.deepEqual(withServerPlace(server, 'chat', false).offeredIn, [])
  assert.deepEqual(withServerPlace(withServerPlace(server, 'ask', true), 'ask', true).offeredIn, ['chat', 'ask'])
  ok('a place is added to Chat, and Chat can be taken away')
}

console.log('The page of a server says when Work asks before a call, as mcp.rs decides it')
{
  const server = (more: Partial<McpServerConfig>): McpServerConfig => ({ id: 'notes', name: 'Notes', command: 'notes', args: [], enabled: true, offeredIn: ['ask'], ...more })
  const box = (internet: boolean, ...write: boolean[]): Partial<McpServerConfig> => ({ sandbox: { internet, folders: write.map((may, i) => ({ path: `/${i}`, write: may })) } })
  for (const more of [{}, box(true), box(false, true), box(false, false, true)]) assert.equal(serverAsks(server(more)).first, true)
  ok('it asks outside the sandbox, with internet, or with a folder it can change')
  for (const more of [box(false), box(false, false)]) assert.equal(serverAsks(server(more)).first, false)
  ok('it does not ask when nothing can leave the sandbox')
  assert.equal(serverAsks(server({ ...box(false), offeredIn: undefined })).first, true)
  ok('Chat always asks')
}

console.log(`\n${n} assertions passed`)
