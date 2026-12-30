/**
 * fake-llama.sh for Windows, as far as a coding run needs it: it says what it
 * can do, serves, and has one plan. It runs the commands that the task names
 * after "Run", one to a line, and answers with what came back.
 */
import { createServer } from 'node:http'

const args = process.argv.slice(2)
const has = (flag) => args.includes(flag)
const after = (flag) => args[args.indexOf(flag) + 1]

if (has('--help')) {
  console.log('Available commands:\n  serve\n  --ctx-size N\n  --gpu-layers N\n  --flash-attn [on|off|auto]\n  --fit [on|off]')
} else if (has('--version')) {
  console.error('version: 0.6.0-dev (build 1, commit abc)')
} else if (has('--port')) {
  serve(Number(after('--port')))
}

function choose(messages) {
  const task = String(messages.findLast((message) => message.role === 'user')?.content ?? '')
  const commands = task.split('\n').filter((line) => line.startsWith('Run ')).map((line) => line.slice(4))
  const results = messages.filter((message) => message.role === 'tool').map((message) => String(message.content))
  const command = commands[results.length]
  if (command === undefined) return { message: { role: 'assistant', content: `Done.\n${results.join('\n')}` }, finish_reason: 'stop' }
  const call = { id: `call_${results.length}`, type: 'function', function: { name: 'run_command', arguments: JSON.stringify({ command }) } }
  return { message: { role: 'assistant', content: '', tool_calls: [call] }, finish_reason: 'tool_calls' }
}

function serve(port) {
  const server = createServer(async (req, res) => {
    let raw = ''
    for await (const chunk of req) raw += chunk
    const answers = {
      '/health': () => ({ status: 'ok' }),
      '/props': () => ({ default_generation_settings: { n_ctx: 8192 }, chat_template_caps: { supports_tools: true, supports_tool_calls: true } }),
      '/v1/chat/completions': () => ({ choices: [choose(JSON.parse(raw).messages)] })
    }
    const answer = answers[req.url.split('?')[0]]
    res.writeHead(answer ? 200 : 404, { 'content-type': 'application/json' }).end(answer ? JSON.stringify(answer()) : '')
  })
  server.listen(port, '127.0.0.1', () => console.error(`main: server is listening on http://127.0.0.1:${port} - starting the main loop`))
}
