/**
 * mock-mcp.sh for Windows: an MCP server over stdin and stdout that has one
 * tool, echo. `no-key` as an argument fails to start; asked to echo "crash",
 * it ends.
 */
import { createInterface } from 'node:readline'

if (process.argv[2] === 'no-key') {
  console.error('MOCK_KEY is not set')
  process.exit(2)
}

const ECHO = { name: 'echo', description: 'Echo text', inputSchema: { type: 'object', properties: { text: { type: 'string' } }, required: ['text'] } }
const answers = {
  initialize: () => ({ protocolVersion: '2025-06-18', capabilities: { tools: {} }, serverInfo: { name: 'mock-mcp', version: '0' } }),
  'tools/list': () => ({ tools: [ECHO] }),
  'tools/call': ({ arguments: { text } }) => {
    if (text === 'crash') {
      console.error('out of luck')
      process.exit(3)
    }
    return { content: [{ type: 'text', text }] }
  }
}

createInterface({ input: process.stdin }).on('line', (line) => {
  if (!line.trim()) return
  const { id, method, params } = JSON.parse(line)
  if (id === undefined) return
  const answer = answers[method]
  console.log(JSON.stringify({ jsonrpc: '2.0', id, ...(answer ? { result: answer(params) } : { error: { code: -32601, message: 'unknown method' } }) }))
})
