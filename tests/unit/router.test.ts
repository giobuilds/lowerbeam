import assert from 'node:assert/strict'
import { embeddingLaunch } from '@shared/embed.js'
import { embeddingModel, generationModels, modelIdOf, routerIds, servedModel, servedModels } from '@shared/served.js'
import { routerLaunchSchema, serverHandoffSchema } from '@shared/schema.js'
import { DEFAULT_LAUNCH_CONFIG, type LaunchConfig, type ServerStatus } from '@shared/types.js'

let n = 0; const ok = (m: string) => { n++; console.log('  ok', m) }

const model = (path: string, patch: Partial<LaunchConfig> = {}): LaunchConfig => ({ ...DEFAULT_LAUNCH_CONFIG, modelPath: path, ...patch })

console.log('names and the preset')
{
  assert.equal(modelIdOf('/m/Qwen3-Coder-30B-A3B-Q4_K_M.gguf'), 'Qwen3-Coder-30B-A3B-Q4_K_M'); ok('a model is named by its file, without .gguf')
  assert.deepEqual(routerIds(['/a/m.gguf', '/b/m.gguf', '/c/n.gguf', '/d/m.gguf']), ['m', 'm-2', 'n', 'm-3']); ok('two files with one name get distinct names')
  const launch = {
    models: [
      model('/models/chat.gguf', { autoFit: false, gpuLayers: 999, contextSize: 16384, parallel: 2 }),
      model('/models/coder.gguf', { autoFit: false, gpuLayers: 20, contextSize: 8192, parallel: 1 })
    ],
    modelsMax: 1
  }
  assert.throws(() => routerLaunchSchema.parse({ models: [], modelsMax: 1 })); assert.throws(() => routerLaunchSchema.parse({ models: launch.models, modelsMax: 0 })); ok('an empty router, or one that may load nothing, is refused')
  const old = serverHandoffSchema.parse({ pid: 1, port: 8080, startedAt: 1, config: launch.models[0], apiKey: null, lan: false })
  assert.equal(old.router, null); ok('a handoff from before router mode still reads, as one model')
  assert.equal(old.config?.embed, false); ok('a saved launch from before embeddings still parses, and it still chats')

  const kept = embeddingLaunch(model('/models/chat.gguf', { embed: true, gpuLayers: 20, extraArgs: '--mlock' }), false)
  assert.equal(kept.embed, false); assert.equal(kept.gpuLayers, 20); assert.equal(kept.extraArgs, '--mlock'); ok('leaving the box unchecked does not turn a chat launch into embeddings, or throw its flags away')
  const embed = embeddingLaunch(model('/models/bge.gguf', { autoFit: true, gpuLayers: 999, contextSize: 0, parallel: 4 }), true)
  assert.equal(embed.embed, true); assert.equal(embed.gpuLayers, 0); assert.equal(embed.parallel, 1); ok('an embedding launch stays off the GPU')
}

console.log('\nthe model a request uses')
{
  const base = { pid: 1, port: 1, loadStage: null, startedAt: 1, error: null, exitCode: null, readyAt: 1, adopted: false, apiKey: null, lan: false }
  const single: ServerStatus = { ...base, phase: 'ready', config: model('/m/one.gguf'), contextPerSlot: 4096, supportsTools: true, modalities: { vision: true, audio: false, video: false }, router: null }
  assert.deepEqual(servedModels(single).map((m) => [m.id, m.state, m.contextPerSlot, m.supportsTools]), [['one', 'loaded', 4096, true]]); ok('one model: the launch is the model')
  assert.equal(servedModel(single, 'anything')!.id, 'one'); ok('and whatever is asked for, it is the one that answers')
  const models = [
    { id: 'a', modelPath: '/m/a.gguf', state: 'unloaded' as const, contextPerSlot: null, supportsTools: false, modalities: null },
    { id: 'b', modelPath: '/m/b.gguf', state: 'loaded' as const, contextPerSlot: 8192, supportsTools: true, modalities: null }
  ]
  const routed: ServerStatus = { ...base, phase: 'ready', config: null, contextPerSlot: null, supportsTools: false, modalities: null, router: { modelsMax: 1, models } }
  assert.equal(servedModel(routed, 'a')!.id, 'a'); ok('a router: the model asked for, loaded or not')
  assert.equal(servedModel(routed, null)!.id, 'b'); assert.equal(servedModel(routed, 'gone')!.id, 'b'); ok('nothing asked for, or a name it does not have: a loaded one')
  assert.deepEqual(servedModels({ ...routed, phase: 'stopped' }), []); ok('a stopped server serves nothing')
  const mixed = [
    { id: 'bert', modelPath: '/m/bert.gguf', state: 'loaded' as const, contextPerSlot: 512, supportsTools: false, modalities: null, embed: true },
    { id: 'chat', modelPath: '/m/chat.gguf', state: 'unloaded' as const, contextPerSlot: null, supportsTools: true, modalities: null, embed: false },
    { id: 'bert2', modelPath: '/m/bert2.gguf', state: 'unloaded' as const, contextPerSlot: null, supportsTools: false, modalities: null, embed: true }
  ]
  const withEmbed: ServerStatus = { ...routed, router: { modelsMax: 2, models: mixed } }
  assert.equal(embeddingModel(withEmbed)!.id, 'bert'); ok('two embedding models: the run uses the first')
  assert.equal(servedModel(withEmbed, null)!.id, 'chat'); assert.equal(servedModel(withEmbed, 'bert')!.id, 'bert'); ok('chat does not default to the embedding model, and naming it still finds it')
  assert.deepEqual(generationModels(withEmbed).map((m) => m.id), ['chat']); ok('the picker’s list is the models that chat')
}

console.log(`\n${n} assertions passed`)
