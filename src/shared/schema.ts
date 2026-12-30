import { z } from 'zod'
import { KV_CACHE_TYPES } from './types.js'

/**
 * Anything arriving from the renderer is untrusted input to a process that
 * spawns subprocesses, so it gets validated here before the supervisor sees it.
 */
/**
 * The official build this app downloaded. The renderer never sends this:
 * the main process writes it after a probe succeeds.
 */
export const managedBuildSchema = z.object({
  tag: z.string().regex(/^b\d+$/),
  backend: z.enum(['vulkan', 'cpu']),
  path: z.string().min(1).max(4096),
  digest: z.string().regex(/^[a-f0-9]{64}$/),
  installedAt: z.string().regex(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{1,3})?Z$/)
})

/**
 * What the Server panel may ask the main process to download.
 * A URL, a path or an asset name is rejected.
 */
export const llamaInstallSchema = z
  .object({
    backend: z.enum(['vulkan', 'cpu']),
    channel: z.enum(['pinned', 'newest'])
  })
  .strict()

/** The Server panel may turn the daily check on or off. A tag or a URL is rejected. */
export const llamaUpdateSetSchema = z.enum(['on', 'off'])

/** A newer pinned build the main process remembered. The renderer does not send this. */
export const llamaOfferSchema = z
  .object({
    tag: z.string().regex(/^b\d+$/),
    backend: z.enum(['vulkan', 'cpu'])
  })
  .strict()

export const launchConfigSchema = z.object({
  modelPath: z.string().min(1),
  autoFit: z.boolean(),
  gpuLayers: z.number().int().min(0).max(9999),
  contextSize: z.number().int().min(0).max(1 << 22),
  flashAttn: z.boolean(),
  noWarmup: z.boolean(),
  cacheTypeK: z.enum(KV_CACHE_TYPES),
  cacheTypeV: z.enum(KV_CACHE_TYPES),
  parallel: z.number().int().min(1).max(64),
  threads: z.number().int().min(-1).max(1024),
  cpuMoeLayers: z.number().int().min(-1).max(9999).default(0),
  mmprojPath: z.string().nullable(),
  alias: z.string().max(200).optional(),
  extraArgs: z.string().max(4000),
  speculative: z.enum(['auto', 'off', 'mtp', 'ngram', 'draft']).optional(),
  draftModelPath: z.string().min(1).nullable().optional(),
  mmprojOffload: z.boolean().optional(),
  /**
   * CPU embeddings, served to other programs. Off when a saved launch predates
   * it, so an old profile still parses and still chats.
   */
  embed: z.boolean().default(false)
})

export type LaunchConfigInput = z.infer<typeof launchConfigSchema>

/** A router launch: each model's own launch, and how many may be resident at once. */
export const routerLaunchSchema = z.object({
  models: z.array(launchConfigSchema).min(1).max(32),
  modelsMax: z.number().int().min(1).max(32)
})

/** Persisted supervisor handoff file, used to adopt or reap a server across restarts. */
export const serverHandoffSchema = z.object({
  pid: z.number().int().positive(),
  port: z.number().int().min(1).max(65535),
  startedAt: z.number(),
  /** One model's launch; null for a router, whose models are in `router`. */
  config: launchConfigSchema.nullable(),
  router: routerLaunchSchema.nullable().default(null),
  /** The key and binding it was launched with, so an adopted server is reached the same way. */
  apiKey: z.string().nullable().default(null),
  lan: z.boolean().default(false)
})

export type ServerHandoff = z.infer<typeof serverHandoffSchema>

/** A benchmark sweep requested from the renderer. */
export const benchRequestSchema = z.object({
  modelPath: z.string().min(1),
  nPrompt: z.number().int().min(0).max(1 << 20),
  nGen: z.number().int().min(0).max(1 << 20),
  repetitions: z.number().int().min(1).max(20),
  gpuLayers: z.array(z.number().int().min(-1).max(9999)).max(12),
  threads: z.array(z.number().int().min(1).max(1024)).max(12),
  cacheTypes: z.array(z.enum(KV_CACHE_TYPES)).max(9),
  flashAttn: z.array(z.enum(['on', 'off', 'auto'])).max(3),
  ubatch: z.array(z.number().int().min(1).max(1 << 16)).max(8)
})

/**
 * A tool invocation from the renderer.
 *
 * The arguments come from model output, so they are shape-checked before
 * anything acts on them rather than trusted because a model produced them.
 */
/**
 * MCP server configurations from the renderer.
 *
 * These become spawned subprocesses, so the shape is checked rather than
 * trusted: the id in particular namespaces tool names.
 */
export const mcpServersSchema = z.array(
  z.object({
    id: z.string().min(1).max(40).regex(new RegExp('^[a-z0-9-]+$'), 'lowercase letters, digits and dashes only'),
    name: z.string().min(1).max(80),
    command: z.string().min(1).max(1000),
    args: z.array(z.string().max(400)).max(40).default([]),
    env: z.record(z.string(), z.string()).optional(),
    enabled: z.boolean().default(false),
    // Strict: a limit this does not know must not be dropped without a word.
    sandbox: z
      .strictObject({
        folders: z.array(z.strictObject({ path: z.string().min(1).max(4096), write: z.boolean().default(false) })).max(20).default([]),
        internet: z.boolean().default(false)
      })
      .optional(),
    offeredIn: z.array(z.enum(['chat', 'ask', 'edit', 'build'])).max(4).optional(),
    toolsOff: z.array(z.string().max(1000)).max(1000).optional()
  })
).max(20)

/** A coding run: one project, one question. The grant is checked separately. */
/** How a run's changes are applied: plain, or as a commit, optionally on a new branch. */
export const applyOptionsSchema = z.object({
  commit: z
    .object({
      message: z.string().min(1).max(2000),
      branch: z.string().min(1).max(200).optional()
    })
    .optional()
})

export const codingStartSchema = z.object({
  projectRoot: z.string().min(1).max(4096),
  task: z.string().min(1).max(4000),
  mode: z.enum(['inspect', 'edit', 'run']).default('inspect'),
  /** Which of the server's models runs it, by the name requests give it; the only one, when absent. */
  model: z.string().min(1).max(512).optional(),
  grant: z
    .object({
      alsoRead: z.array(z.string().min(1).max(4096)).max(8).default([]),
      network: z.boolean().default(false),
      install: z.boolean().default(false)
    })
    .optional(),
  repoMap: z.boolean().optional(),
  repoMapTool: z.boolean().optional(),
  snapshot: z.boolean().optional(),
  snapshotTriggerShare: z.number().gt(0).lt(1).optional(),
  snapshotKeepShare: z.number().gt(0).lt(1).optional()
})

export const toolRunSchema = z.object({
  name: z.string().min(1).max(64),
  args: z.record(z.string(), z.unknown()).default({}),
  /** Set only after the person allows an MCP call. Absent or false refuses one. */
  confirmed: z.boolean().optional()
})

/** A download request from the renderer. */
export const downloadRequestSchema = z.object({
  // Repo ids are "org/name"; anything else would be interpolated into a
  // filesystem path and a subprocess argument.
  repo: z
    .string()
    .min(3)
    .max(200)
    .regex(/^[A-Za-z0-9._-]+\/[A-Za-z0-9._-]+$/, 'expected a Hugging Face repo id like org/name'),
  file: z
    .string()
    .min(1)
    .max(300)
    .regex(/^[A-Za-z0-9._\/-]+\.gguf$/i, 'expected a .gguf file name')
    .refine((f) => !f.includes('..'), 'path traversal is not allowed'),
  expectedBytes: z.number().int().min(0)
})

/** A binary verification request from the renderer. */
export const healthCheckRequestSchema = z.object({
  modelPath: z.string().min(1),
  gpuLayers: z.number().int().min(0).max(9999)
})

/** A VRAM planning request from the renderer. */
export const planRequestSchema = z.object({
  modelPath: z.string().min(1),
  gpuLayers: z.number().int().min(0).max(9999),
  contextSize: z.number().int().min(1).max(1 << 22),
  cacheTypeK: z.enum(KV_CACHE_TYPES),
  cacheTypeV: z.enum(KV_CACHE_TYPES),
  parallel: z.number().int().min(1).max(64),
  cpuMoeLayers: z.number().int().min(-1).max(9999).default(0),
  speculative: z.enum(['auto', 'off', 'mtp', 'ngram', 'draft']).optional(),
  draftModelPath: z.string().min(1).nullable().optional(),
  mmprojPath: z.string().min(1).nullable().optional(),
  mmprojOffload: z.boolean().optional()
})
