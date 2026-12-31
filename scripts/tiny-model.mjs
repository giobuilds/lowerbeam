/**
 * A language model of 100 KB with random weights, for tests: llama.cpp loads
 * it and generates from it like any other, and what it says is nonsense.
 * https://github.com/ggml-org/ggml/blob/master/docs/gguf.md
 */
const u32 = (n) => Buffer.from(Uint32Array.of(n).buffer)
const u64 = (n) => Buffer.from(BigUint64Array.of(BigInt(n)).buffer)
const f32 = (n) => Buffer.from(Float32Array.of(n).buffer)
const text = (s) => Buffer.concat([u64(Buffer.byteLength(s)), Buffer.from(s)])

/** Each kind of value: its number in the format, and how it is written. */
const U32 = [4, u32]
const I32 = [5, u32]
const F32 = [6, f32]
const TEXT = [8, text]
const listOf = ([id, write]) => [9, (list) => Buffer.concat([u32(id), u64(list.length), ...list.map(write)])]

export function tinyModel() {
  const width = 32
  const hidden = 64
  // Unknown, start, end, then every byte: any text can be written with these.
  const tokens = ['<unk>', '<s>', '</s>', ...Array.from({ length: 256 }, (_, i) => `<0x${i.toString(16).toUpperCase().padStart(2, '0')}>`)]
  const about = [
    ['general.architecture', TEXT, 'llama'],
    ['general.name', TEXT, 'Lowerbeam test model'],
    ['llama.context_length', U32, 2048],
    ['llama.embedding_length', U32, width],
    ['llama.block_count', U32, 1],
    ['llama.feed_forward_length', U32, hidden],
    ['llama.attention.head_count', U32, 2],
    ['llama.attention.layer_norm_rms_epsilon', F32, 1e-5],
    ['llama.rope.dimension_count', U32, width / 2],
    ['tokenizer.ggml.model', TEXT, 'llama'],
    ['tokenizer.ggml.tokens', listOf(TEXT), tokens],
    ['tokenizer.ggml.scores', listOf(F32), tokens.map(() => 0)],
    ['tokenizer.ggml.token_type', listOf(I32), tokens.map((_, i) => (i === 0 ? 2 : i < 3 ? 3 : 6))],
    ['tokenizer.ggml.bos_token_id', U32, 1],
    ['tokenizer.ggml.eos_token_id', U32, 2],
    ['tokenizer.chat_template', TEXT, "{% for message in messages %}{{ message['role'] + ': ' + message['content'] + '\\n' }}{% endfor %}"]
  ]
  const tensors = [
    ['token_embd.weight', [width, tokens.length]],
    ['output_norm.weight', [width]],
    ['output.weight', [width, tokens.length]],
    ['blk.0.attn_norm.weight', [width]],
    ['blk.0.attn_q.weight', [width, width]],
    ['blk.0.attn_k.weight', [width, width]],
    ['blk.0.attn_v.weight', [width, width]],
    ['blk.0.attn_output.weight', [width, width]],
    ['blk.0.ffn_norm.weight', [width]],
    ['blk.0.ffn_gate.weight', [width, hidden]],
    ['blk.0.ffn_down.weight', [hidden, width]],
    ['blk.0.ffn_up.weight', [width, hidden]]
  ]
  // The same weights every time.
  let seed = 1
  const random = () => ((seed = (seed * 48271) % 0x7fffffff) / 0x7fffffff - 0.5) / 2
  const pad = (bytes) => Buffer.concat([bytes, Buffer.alloc((32 - (bytes.length % 32)) % 32)])
  let offset = 0
  const names = []
  const weights = []
  for (const [name, shape] of tensors) {
    names.push(text(name), u32(shape.length), ...shape.map(u64), u32(0), u64(offset))
    const data = pad(Buffer.from(Float32Array.from({ length: shape.reduce((a, b) => a * b) }, random).buffer))
    weights.push(data)
    offset += data.length
  }
  const values = about.flatMap(([key, [id, write], value]) => [text(key), u32(id), write(value)])
  return Buffer.concat([pad(Buffer.concat([Buffer.from('GGUF'), u32(3), u64(tensors.length), u64(about.length), ...values, ...names])), ...weights])
}
