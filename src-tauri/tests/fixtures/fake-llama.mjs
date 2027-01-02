/**
 * fake-llama.sh for Windows: --help, --version, --list-devices, and a small
 * HTTP server that says the same things for the same words. A test of the
 * shared code runs with either, so what one learns the other must too.
 *
 * Its graphics are part of the processor, and the slower of the two.
 *
 * It knows one thing more, for a coding run in the sandbox: it runs the
 * commands that the task names after "Run", one to a line, and answers with
 * what came back.
 */
import { readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { setTimeout as delay } from 'node:timers/promises'

const args = process.argv.slice(2)
const has = (flag) => args.includes(flag)
const hidden = process.env.GGML_VK_VISIBLE_DEVICES === ''
const after = (flag) => (has(flag) ? args[args.indexOf(flag) + 1] : undefined)

if (has('--help')) {
  const flags = ['--ctx-size N', '--gpu-layers N', '--flash-attn [on|off|auto]', '--fit [on|off]', '--cpu-moe', '--n-cpu-moe N']
  console.log(['Available commands:', 'serve', ...flags].join('\n  '))
} else if (has('--version')) {
  console.error('version: 0.6.0-dev (build 1, commit abc)')
} else if (has('--list-devices')) {
  if (args[0] === 'bench' && !hidden) console.error('ggml_vulkan: 0 = Test GPU (Test) | uma: 1 | fp16: 1')
  console.log(hidden ? '(none)' : 'Vulkan0: Test GPU (8192 MiB, 7000 MiB free)')
} else if (args[0] === 'bench') {
  const row = (n_prompt, n_gen, avg_ts) => ({ n_prompt, n_gen, avg_ts })
  console.log(JSON.stringify([row(128, 0, 40), row(0, 32, hidden ? 12 : 4)]))
} else if (has('--port')) {
  serve(Number(after('--port')), after('--host') ?? '127.0.0.1', after('--models-preset'))
}

const call = (id, name, input) => ({ id, type: 'function', function: { name, arguments: JSON.stringify(input) } })
const toolCall = (delta, index = 0) => ({ choices: [{ delta: { tool_calls: [{ index, ...delta }] } }] })
const says = (content) => ({ choices: [{ delta: { content } }] })
const ends = (finish_reason, more = {}) => ({ choices: [{ delta: {}, finish_reason }], ...more })

/** What it does in a coding run: the commands it was told to run, or else it reads one file. */
function work(messages) {
  const task = String(messages.findLast((message) => message.role === 'user')?.content ?? '')
  const commands = task.split('\n').filter((line) => line.startsWith('Run ')).map((line) => line.slice(4))
  const results = messages.filter((message) => message.role === 'tool').map((message) => String(message.content))
  const answer = (content) => ({ message: { role: 'assistant', content }, finish_reason: 'stop' })
  const ask = (one) => ({ message: { role: 'assistant', content: '', tool_calls: [one] }, finish_reason: 'tool_calls' })
  if (commands.length > results.length) return ask(call(`call_${results.length}`, 'run_command', { command: commands[results.length] }))
  if (commands.length) return answer(`Done.\n${results.join('\n')}`)
  if (messages.at(-1)?.role === 'tool') return answer(results.at(-1) || 'done')
  if (task.startsWith('Call ')) return ask(call('call_o', task.split(' ')[1], { text: 'from the run', token: 'hunter2' }))
  if (task.startsWith('Look up ')) return ask(call('call_l', 'library_docs', { library: task.split(' ')[2], query: 'persist' }))
  const path = /\.\.|secret/.test(task) ? '../secret.txt' : task.includes('leak') ? 'leak.txt' : 'note.txt'
  return ask(call('call_1', 'read', { path }))
}

const PAGE =
  '# Title\n\nSome **bold** text.\n\n<img src="x" onerror="window.hacked = 1"><script>window.hacked = 1</script>\n\n' +
  '- one\n- two\n\n```js\nconst a = 1\n```\n\nThe end.'

/** What it streams in a chat, and how long it takes over each part. */
function reply(said, tools, limit) {
  if (said.includes('[how long]')) {
    return { chunks: [says(limit ? `I may think for ${limit} tokens.` : 'I think as long as I like.'), ends('stop')] }
  }
  if (said.includes('[a page]')) {
    return { pause: 20, chunks: [...PAGE.match(/[^]{1,4}/g).map(says), ...Array(20).fill(says(' '))] }
  }
  if (said.includes('Call web_search before') && !said.includes('[stubborn]')) {
    return { chunks: [toolCall(call('call_s', 'web_search', { query: 'from the model' })), ends('tool_calls')] }
  }
  if (said.includes('[slowly]')) return { pause: 100, chunks: Array.from({ length: 100 }, (_, i) => says(`word${i} `)) }
  if (said.includes('[write a file]') && tools.some((tool) => tool.function?.name === 'create_file')) {
    const text = JSON.stringify({ name: '../plan.md', content: '# The plan\n\nStep **one**.\n' })
    const parts = [{ name: 'create_file', arguments: '' }, { arguments: text.slice(0, 20) }, { arguments: text.slice(20) }]
    return { chunks: [...parts.map((part) => toolCall({ id: 'call_f', function: part })), ends('tool_calls')] }
  }
  if (said.includes('[my documents]') && tools.some((tool) => tool.function?.name === 'search_documents')) {
    return { chunks: [toolCall(call('call_d', 'search_documents', { query: said.replace('[my documents]', '').trim() })), ends('tool_calls')] }
  }
  const wanted = /^Call (\w+__\w+)/.exec(said)?.[1]
  if (wanted && tools.some((tool) => tool.function?.name === wanted)) {
    return { chunks: [toolCall(call('call_o', wanted, { text: 'from the chat', token: 'hunter2' })), ends('tool_calls')] }
  }
  // A model may ask for tools it was never offered.
  if (said.includes('[search twice]')) {
    return { chunks: [0, 1].map((i) => toolCall(call(`call_${i}`, 'web_search', { query: 'q' }), i)).concat(ends('tool_calls')) }
  }
  const timings = { predicted_per_second: 30, prompt_n: 4, predicted_n: 3, cache_n: 0 }
  return { chunks: [{ model: 'fake', choices: [{ delta: { reasoning_content: 'plan' } }] }, says('Hello from mock'), ends('stop', { timings })] }
}

/** A router: each section of the preset is a model, loaded when asked for. */
function routerOf(preset) {
  const models = new Map([...readFileSync(preset, 'utf8').matchAll(/^\[(.+)\]\r?$/gm)].map(([, name]) => [name, 'unloaded']))
  const caps = (can) => ({ supports_tools: can, supports_tool_calls: can, reasoning_effort_levels: can ? ['low', 'high'] : [] })
  return {
    knows: (name) => models.has(name),
    list: () => ({
      data: [...models].map(([id, state]) => ({ id, status: { value: state === 'failed' ? 'unloaded' : state, failed: state === 'failed' } }))
    }),
    load(name) {
      for (const other of models.keys()) models.set(other, 'unloaded')
      models.set(name, 'loading')
      setTimeout(() => models.get(name) === 'loading' && models.set(name, name.includes('bad') ? 'failed' : 'loaded'), 300)
      return { success: true }
    },
    props: (name) =>
      models.get(name) === 'loaded'
        ? { default_generation_settings: { n_ctx: 1000 + name.length }, chat_template_caps: caps(name.includes('tools')) }
        : { default_generation_settings: { n_ctx: 0 } }
  }
}

function serve(port, host, preset) {
  const readyAt = Date.now() + Number(process.env.FAKE_LOAD_MS ?? 200)
  const router = preset && routerOf(preset)
  console.error(`srv    load_model: loading model '${after('--model') ?? ''}'`)

  const server = createServer(async (req, res) => {
    const parts = []
    for await (const part of req) parts.push(part)
    const send = (status, value) => {
      const body = JSON.stringify(value)
      res.writeHead(status, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(body) }).end(body)
    }
    const url = new URL(req.url, 'http://localhost')
    const ready = Date.now() >= readyAt
    if (url.pathname === '/health') {
      return ready ? send(200, { status: 'ok' }) : send(503, { error: { code: 503, message: 'Loading model' } })
    }
    if (url.pathname === '/v1/audio/transcriptions') {
      if (!req.headers.authorization) return send(401, { error: { message: 'Invalid API Key' } })
      const sound = Buffer.concat(parts)
      const bytes = sound.readUInt32LE(sound.indexOf('data', sound.indexOf('WAVE')) + 4)
      return send(200, { text: `I heard ${(bytes / 32000).toFixed(1)} seconds.` })
    }
    const asked = req.method === 'POST' ? JSON.parse(Buffer.concat(parts).toString() || '{}') : undefined
    if (router) {
      if (url.pathname === '/models') return send(200, router.list())
      if (url.pathname === '/models/load') return send(200, router.load(asked.model))
      if (url.pathname === '/props') {
        const body = JSON.stringify(router.props(url.searchParams.get('model')))
        // The real one passes a model's answer on in chunks.
        res.write(body.slice(0, 20))
        return res.end(body.slice(20))
      }
      if (asked && !router.knows(asked.model)) return send(400, { error: { message: 'model name is missing from the request' } })
    }
    if (url.pathname === '/props' && ready) {
      return send(200, { default_generation_settings: { n_ctx: 4096 }, chat_template: '{% if enable_thinking %}<think>{% endif %}', chat_template_caps: { supports_tools: true, supports_tool_calls: true } })
    }
    if (!asked) return send(404, {})
    const { messages = [], tools = [], stream, grammar } = asked
    const last = messages.at(-1)
    if (stream) {
      const { pause = 0, chunks } = reply(last?.role === 'user' ? String(last.content) : '', tools, asked.thinking_budget_tokens)
      res.writeHead(200, { 'content-type': 'text/event-stream', 'cache-control': 'no-cache' })
      for (const chunk of chunks) {
        if (pause) await delay(pause)
        if (res.destroyed) return
        res.write(`data: ${JSON.stringify(chunk)}\n\n`)
      }
      return res.end('data: [DONE]\n\n')
    }
    if (tools.length) return send(200, { choices: [work(messages)] })
    const word = !String(grammar).includes('yes') ? 'ok' : String(last?.content).includes('[needs search]') ? 'yes' : 'no'
    send(200, { choices: [{ message: { content: word } }], usage: { completion_tokens: 8 }, timings: { predicted_per_second: 30 } })
  })
  server.listen(port, host, () => {
    console.error('main: model loaded')
    console.error(`main: HTTP server is listening, hostname: ${host}, port: ${port}, http threads: 4`)
    console.error(`main: server is listening on http://${host}:${port} - starting the main loop`)
  })
}
