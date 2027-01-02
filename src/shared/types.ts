import type { OutputSetting } from './structuredOutput.js'
/**
 * The contract between the main process and the renderer.
 * Everything crossing IPC is defined here and validated with the zod schemas
 * in ./schema.ts before it is trusted on either side.
 */

/** Lifecycle of the supervised llama-server process. */
export type ServerPhase =
  | 'stopped'
  | 'starting' // spawned, no output parsed yet
  | 'loading' // model is being read into memory / offloaded
  | 'ready' // GET /health returned 200
  | 'degraded' // was ready, health checks now failing
  | 'stopping'
  | 'crashed' // exited without us asking

/** Flags we hand to llama-server. Only the ones the UI actually exposes. */
export interface LaunchConfig {
  /** Absolute path to a .gguf file. */
  modelPath: string
  /**
   * Let llama.cpp size the launch itself.
   *
   * Modern builds default `--fit on`, which adjusts *unset* arguments to fit
   * device memory. Passing an explicit -ngl and -c suppresses that, so auto-fit
   * works by deliberately omitting them and letting llama.cpp decide — it knows
   * its own allocator better than any estimate can.
   */
  autoFit: boolean
  /** -ngl: layers to offload to VRAM. */
  gpuLayers: number
  /** -c: context size in tokens. */
  contextSize: number
  /** -fa: flash attention. */
  flashAttn: boolean
  /** -ctk / -ctv: KV cache quantisation. */
  cacheTypeK: KvCacheType
  cacheTypeV: KvCacheType
  /**
   * --no-warmup: skip the empty warmup run. Normally worth keeping, but the
   * warmup pass segfaults on some ROCm builds (reproduced on gfx1032 / RX 6600
   * with llama-cpp b6153), so it has to be switchable.
   */
  noWarmup: boolean
  /**
   * -np: how many conversations can generate at once. llama.cpp decodes one
   * sequence per slot and queues the rest. Note that `-c` is the *total*
   * context and is divided across slots, so more slots means less context each.
   */
  parallel: number
  /** -t: generation threads. -1 lets llama.cpp decide. */
  threads: number
  /**
   * Mixture-of-experts weights kept in system RAM while the rest is offloaded:
   * 0 none, -1 every layer's (--cpu-moe), N the first N layers' (--n-cpu-moe N).
   * On an 8 GB card this is what makes a 30B-A3B usable: attention stays on
   * the GPU and only the few active experts are read from RAM each token.
   */
  cpuMoeLayers: number
  /**
   * --mmproj: multimodal projector. Without it a vision model loads as
   * text-only, silently — it starts and answers, it just cannot see.
   */
  mmprojPath: string | null
  /** --alias: the model name reported over the API. */
  alias?: string
  /** Extra raw flags, split on whitespace. Escape hatch for anything unmodelled. */
  extraArgs: string
  /**
   * Speculative decoding: guess a few tokens cheaply and have the model check
   * them in one pass. `mtp` uses the model's own multi-token-prediction head,
   * `ngram` looks up repeats in the text so far (~16 MiB), `draft` a small
   * model with the same tokenizer. `auto` (the default) turns n-gram lookup
   * on for coding edits and leaves speculation off for prose chat, unless a
   * measurement opts in. Absent means auto.
   */
  speculative?: SpeculativeSetting
  /** The draft model, for `speculative: 'draft'`. */
  draftModelPath?: string | null
  /**
   * Where the vision projector runs. On the GPU an image is read in about a
   * second, at the cost of over a gigabyte of VRAM; on the CPU it takes a
   * few seconds and the model keeps that memory. Absent means the GPU, as
   * llama.cpp does.
   */
  mmprojOffload?: boolean
  /**
   * This process only embeds text, for the coding `find` tool. It is launched
   * on the CPU and is not a model anyone chats with. Absent means it generates.
   * A saved one-model launch does not carry this: turning it on there would
   * make the file unable to chat the next time it was launched alone.
   * False when a launch predates the flag; the schema fills that in.
   */
  embed: boolean
}

export type SpeculativeMode = 'off' | 'mtp' | 'ngram' | 'draft'
/** Auto follows the task; the others are an explicit choice. */
export type SpeculativeSetting = SpeculativeMode | 'auto'

/** One of the two launches *Measure the gain* times. */
export interface SpeculationRun {
  /** Tokens a second on the code rewrite. */
  code: number
  /** Tokens a second on the short story. */
  prose: number
  /** Drafted and accepted tokens on the rewrite. */
  codeDrafted: number
  codeAccepted: number
  /** Drafted and accepted tokens on the story. */
  proseDrafted: number
  proseAccepted: number
  /** Both requests, so one acceptance rate is still available. */
  drafted: number
  accepted: number
  /** Context `--fit` chose for this launch, from `/props` `n_ctx`. */
  context: number
}

/** Generation speed with and without speculative decoding, on the same launch and requests. */
export interface SpeculationMeasure {
  mode: SpeculativeMode
  modelPath: string
  draftModelPath: string | null
  without: SpeculationRun
  with: SpeculationRun
  measuredAt: number
}

export const KV_CACHE_TYPES = [
  'f32',
  'f16',
  'bf16',
  'q8_0',
  'q5_1',
  'q5_0',
  'iq4_nl',
  'q4_1',
  'q4_0'
] as const
export type KvCacheType = (typeof KV_CACHE_TYPES)[number]

export const DEFAULT_LAUNCH_CONFIG: Omit<LaunchConfig, 'modelPath'> = {
  autoFit: true,
  gpuLayers: 999,
  contextSize: 4096,
  flashAttn: true,
  noWarmup: false,
  cacheTypeK: 'f16',
  mmprojPath: null,
  cacheTypeV: 'f16',
  // Matches llama.cpp's own default. Forcing 1 here would silently prevent
  // concurrent conversations, which is the point of having slots at all.
  parallel: 4,
  threads: -1,
  cpuMoeLayers: 0,
  extraArgs: '',
  speculative: 'auto',
  embed: false
}

/** Everything the UI needs to render the server panel. */
export interface ServerStatus {
  phase: ServerPhase
  /** Present from 'starting' onwards. */
  pid: number | null
  port: number | null
  /** The config the running process was launched with, not the one being edited. */
  config: LaunchConfig | null
  /**
   * Human-readable stage while phase === 'loading', else null.
   * llama-server emits no load percentage (only per-slot prompt progress), so
   * this is a discrete stage from its stderr, never a fabricated 0..100 bar.
   */
  loadStage: string | null
  /** ms since epoch the current launch attempt began, for an elapsed-time display. */
  startedAt: number | null
  /** Populated on 'crashed' / failed start. */
  error: string | null
  /** Exit code of the last run, if it has exited. */
  exitCode: number | null
  /** ms since epoch the process reached 'ready'. */
  readyAt: number | null
  /** True when we adopted a server that was already running rather than spawning it. */
  adopted: boolean
  /**
   * Context each conversation gets, read from /props once ready.
   * `--ctx-size` is shared out between slots, so this is the total divided by
   * `--parallel` — and it is what a chat runs out of, not the total.
   */
  contextPerSlot: number | null
  /**
   * What the running model can accept, read from /props once it is ready.
   * Null until then, since it cannot be known before the model loads.
   */
  modalities: { vision: boolean; audio: boolean; video: boolean } | null
  /**
   * Whether the loaded model's chat template can express tool calls. Enabling
   * tools against a template that cannot is silently useless, so it is read
   * from the server rather than assumed.
   */
  supportsTools: boolean
  /** The reasoning efforts it knows, lowest first. Null when it does not think before it answers. */
  effortLevels?: string[] | null
  /** The API key the running server was launched with; null when it has none. Every client sends it. */
  apiKey: string | null
  /** Whether the running server listens on the local network as well as this computer. */
  lan: boolean
  /**
   * Router mode: one server, several models, each loaded on demand with its
   * own launch, at most `modelsMax` resident at once. `config` is null then,
   * and the fields above that describe one model are unset: each model's
   * own are here. Null for an ordinary one-model launch.
   */
  router: { modelsMax: number; models: ServedModel[] } | null
}

/**
 * A model the running server can answer for, under the name a request gives
 * it. One per launch normally; in router mode one per model in the preset,
 * with what it can do known only once it has been loaded.
 */
export interface ServedModel {
  /** The name a request sends as `model`. */
  id: string
  modelPath: string
  state: 'loaded' | 'loading' | 'unloaded' | 'failed'
  contextPerSlot: number | null
  supportsTools: boolean
  effortLevels?: string[] | null
  modalities: { vision: boolean; audio: boolean; video: boolean } | null
  /**
   * True when this model only embeds project text for the coding `find` tool.
   * Chat and coding do not select it. Absent means it generates.
   */
  embed?: boolean
}

/** A router-mode launch: each model with its own launch, and how many may be resident at once. */
export interface RouterLaunch {
  models: LaunchConfig[]
  modelsMax: number
}

/**
 * The server as an API for other programs — editors, agents, scripts: a port
 * that stays put, a key, and the local network only when asked for and only
 * with a key. Applies from the next launch.
 */
export interface LocalApiSettings {
  /** A fixed port, or null for a free one each launch. */
  port: number | null
  /** Sent as a Bearer token by every client; empty for none. */
  apiKey: string
  /** Listen on every interface, not only loopback. Refused without a key. */
  lan: boolean
}

export const DEFAULT_LOCAL_API: LocalApiSettings = { port: null, apiKey: '', lan: false }

export type LogStream = 'stdout' | 'stderr' | 'app'

export interface LogLine {
  /** Monotonic, assigned by the ring buffer. Renderer uses it to de-dup and to ask for deltas. */
  seq: number
  ts: number
  stream: LogStream
  text: string
}

/**
 * llama.cpp ships in two shapes, and they are not interchangeable:
 *  - 'llama-server': the long-standing standalone binary (what distro packages ship)
 *  - 'unified': the newer single `llama` CLI where `llama serve` replaces it
 * Searching only for a file named `llama-server` silently misses the second and
 * can land on a stale distro build the user does not actually use.
 */
export type BinaryKind = 'llama-server' | 'unified'

/** One documented option, exactly as the installed binary describes it. */
export interface FlagDocView {
  names: string
  argument: string
  description: string
  section: string
  env: string | null
}

/** Result of probing an installed llama.cpp. */
export interface BinaryInfo {
  /** Resolved absolute path to the executable. */
  path: string
  kind: BinaryKind
  /** Subcommand to prepend to argv — [] for llama-server, ['serve'] for the unified CLI. */
  argvPrefix: string[]
  /** Raw --version line, e.g. "0.3.0-dev (build 10679, commit 50f068fff)". */
  version: string
  /** Long flag names the binary advertises in --help, e.g. "--flash-attn". */
  flags: string[]
  /** Every option with its own description, for the in-app reference. */
  flagDocs: FlagDocView[]
  /**
   * Newer builds take `--flash-attn on|off|auto`; older ones treat it as a bare
   * boolean. Passing the wrong form makes the server exit before it starts.
   */
  flashAttnStyle: 'bare' | 'value'
  /** Devices from --list-devices. Empty on a CPU-only build, and where the processor was chosen over the graphics. */
  devices: GpuDevice[]
  /** Human-readable label for the picker, e.g. "llama serve — 0.3.0-dev". */
  label: string
}

/** The llama.cpp that came with this version of the app. */
export interface IncludedLlama {
  path: string
  /** The Microsoft Store version downloads no other one. The Linux packages can. */
  only: boolean
}

/** The official build kept in the app's data folder, after a probe has passed. */
export interface ManagedBuild {
  tag: string
  backend: 'vulkan' | 'cpu'
  path: string
  digest: string
  installedAt: string
}

/** The binary now in use, and the list the picker shows. */
export interface BinarySelection {
  binary: BinaryInfo
  binaries: BinaryInfo[]
}

/** Bytes received of an official-build download. `total` is the asset size. */
export interface LlamaDownloadProgress {
  received: number
  total: number
}

/**
 * The daily llama.cpp check, as the Models page shows it.
 * The renderer reads this. It does not send a tag, a path or a URL back.
 */
export interface LlamaUpdateView {
  /** Off unless the person turned the check on. */
  enabled: boolean
  /** A newer pinned tag, such as `b11430`, or null when nothing should be offered. */
  offerTag: string | null
  /** The previous managed tag kept on disk, such as `b11429`, or null. */
  rollbackTag: string | null
}

export type RunsOn = 'graphics' | 'processor'

/** Tokens a second, reading a prompt and writing an answer. */
export interface RunSpeed {
  prompt: number
  generation: number
}

/** Dictation: the speech model it needs, and what it is doing. */
export interface DictationView {
  /** What the speech model is called. */
  model: string
  /** It is on this computer. */
  ready: boolean
  downloading: boolean
  size: number
  received: number
  /** Counts the dictations, so that what is said of one is not taken for another. */
  talk: number
  /** `writing`: the microphone is off, and the last of it is being written down. */
  phase: 'idle' | 'listening' | 'writing'
  /** How loud it is now, from 0 to 1. */
  level: number
  seconds: number
  /** Why the last download or dictation ended early. */
  error: string | null
}

/** What the first-run setup cannot know by itself. */
export interface SetupView {
  /** Nobody has gone through it or skipped it, and the app has no model to start with. */
  due: boolean
  /** Null where the system does not say what its processor is called. */
  processor: string | null
  ramBytes: number
  system: 'Windows' | 'Linux'
}

/** Which graphics llama.cpp finds, and whether it uses them or the processor. */
export interface GraphicsView {
  /** `integrated` is whether they are part of the processor, or null where llama.cpp does not say. */
  devices: { name: string; integrated: boolean | null }[]
  /** All of them are part of the processor, so either of the two can be the faster one. */
  shared: boolean
  uses: RunsOn
  /** Null until it was tested. A speed is null for the one that could not run the model. */
  test: { model: string; llama: string; graphics: RunSpeed | null; processor: RunSpeed | null; at: number } | null
  testing: boolean
}

export interface GpuDevice {
  /** e.g. "ROCm0" */
  id: string
  name: string
  totalMiB: number
  freeMiB: number
}

/**
 * Live readings from the card. llama.cpp's device list is only a name and a
 * VRAM total, which cannot show why a run slowed down. The PCI ids are for a
 * later profile match; nothing here is stored or sent.
 */
export interface GpuSensor {
  /** DRM node such as `card0`, or `nvidia0` when only nvidia-smi answered. */
  id: string
  vendor: 'amd' | 'nvidia'
  /** Lowercase `0x1002` form. Null when the driver did not say. */
  vendorId: string | null
  deviceId: string | null
  /** Marketing name when the driver printed one. AMD sysfs usually has none. */
  name: string | null
  /** Total VRAM in MiB, so this can be paired with a llama.cpp device. */
  vramMiB: number | null
  /** Edge temperature in °C. */
  tempC: number | null
  /** Junction or hotspot in °C, when the driver reports it apart from the edge. */
  junctionC: number | null
  /** Draw in watts. */
  powerW: number | null
  /** The card's power cap in watts. */
  powerLimitW: number | null
  /** Graphics clock in MHz. */
  clockMHz: number | null
  /** Highest graphics clock the driver lists, in MHz. */
  clockMaxMHz: number | null
  /**
   * Set only from a driver flag or from sitting on the published limit.
   * A low clock by itself is not a limit: an idle card also clocks down.
   */
  limit: 'temperature' | 'power' | 'temperature-and-power' | null
}

/** Mirrors main/planner.ts VramPlan; duplicated here so the renderer can type it. */
/**
 * What a router launch can hold at once. Every model is planned with its own
 * launch; the worst case is the `modelsMax` largest resident together, each
 * a process of its own with its own backend overhead.
 */
export interface RouterPlanView {
  models: Array<{ id: string; modelPath: string; totalMiB: number; contextPerSlot: number; error: string | null }>
  /** The models that make the worst case, largest first. */
  worstCase: string[]
  worstCaseMiB: number
  freeMiB: number | null
  fits: boolean | null
}

export interface VramPlanView {
  offloadedLayers: number
  totalLayers: number
  weightsMiB: number
  kvCacheMiB: number
  computeMiB: number
  backendOverheadMiB: number
  totalMiB: number
  freeMiB: number | null
  fits: boolean | null
  maxGpuLayers: number | null
  contextPerSlot: number
  slots: number
  /** Blocks with experts on a mixture-of-experts model; null on a dense one. */
  moeBlocks: number | null
  /** Expert weights held in system RAM by --cpu-moe / --n-cpu-moe. */
  expertsOnCpuMiB: number
  notes: string[]
  speculationMiB: number
  projectorMiB: number
  /** Cache types this plan was costed with, after any automatic fallback. */
  cacheTypeK?: string
  cacheTypeV?: string
  /** True when the planner picked q8_0 because f16 would not fit. */
  kvCacheAuto?: boolean
}

/** Mirrors main/registry.ts ModelEntry. */
export interface ModelEntryView {
  path: string
  fileName: string
  fileSize: number
  architecture: string
  name: string
  blockCount: number | null
  contextLength: number | null
  embeddingLength: number | null
  headCount: number | null
  headCountKv: number | null
  quant: string | null
  parameterCount: number | null
  hasChatTemplate: boolean
  vocabSize: number | null
  /** Multi-token-prediction heads the file carries: speculative decoding with no draft model. */
  nextnLayers?: number | null
  tokenizerModel?: string | null
  tokenizerPre?: string | null
  mtimeMs: number
  error?: string
  isProjector: boolean
  /** When a launch of this file last became ready. Null until then. */
  lastUsedAt?: number | null
  /**
   * How many library entries share this file name and size, including this one.
   * More than one means the same model is on disk in more than one folder.
   */
  copies?: number
  /** Projector sitting beside this model, if any — needed for vision. */
  projectorPath?: string
}

/** What `llama fit-params` recommends for a model on this machine. */
export interface FitSuggestion {
  contextSize: number | null
  /** -1 means "offload everything". */
  gpuLayers: number | null
  /** Raw argument string as printed, for display. */
  raw: string
}

export type HealthStep = 'spawn' | 'load' | 'ready' | 'inference' | 'stop'

export interface HealthCheckResult {
  binaryPath: string
  ok: boolean
  /** Steps in the order they were attempted. */
  steps: Array<{ step: HealthStep; ok: boolean; detail: string; ms: number }>
  /** Populated when a step failed. */
  error: string | null
  /** Tokens per second from the probe request, when it got that far. */
  tokensPerSecond: number | null
  checkedAt: number
}

/** A GGUF-carrying repo on Hugging Face. */
export interface HfModel {
  id: string
  downloads: number
  likes: number
  /** Gated repos need an accepted licence and a token, and fail confusingly without one. */
  gated: boolean
  lastModified: string | null
}

export interface HfFile {
  path: string
  size: number
  /** A split model, offered as its first part. `size` is all of them, and they are downloaded together. */
  shard: boolean
  /**
   * A multimodal projector rather than a model. Offering it as a download
   * choice hands the user a file that cannot be launched, so it is fetched
   * alongside its model instead.
   */
  isProjector: boolean
  /**
   * An MTP head or a speculative-decoding draft. It is a GGUF file, but Chat
   * cannot run it on its own; it only drafts for another model.
   */
  isDraft: boolean
}

/** One row of `llama bench` output. */
export interface BenchResult {
  /** Prompt processing and generation are different workloads with different speeds. */
  kind: 'prompt' | 'generation'
  tokensPerSecond: number
  stddev: number
  gpuLayers: number
  threads: number
  cacheTypeK: string
  cacheTypeV: string
  flashAttn: 'on' | 'off' | 'auto'
  ubatch: number
  nPrompt: number
  nGen: number
  backend: string
  modelType: string
  buildCommit: string
}

/** A Model Context Protocol server, as configured by the user. */
export interface McpServerConfig {
  /** Short identifier, also used to namespace this server's tool names. */
  id: string
  name: string
  command: string
  args: string[]
  env?: Record<string, string>
  enabled: boolean
  /** The box a local server runs in. Absent, it runs outside and reaches what the person can. */
  sandbox?: McpSandbox
  /** Where its tools are offered. Absent, only in Chat. */
  offeredIn?: McpPlace[]
  /** Its tools that are switched off, by the names the server gives them. */
  toolsOff?: string[]
}

/** Where a model can be offered a server's tools: Chat, and the modes of a coding run (inspect, edit, run). */
export type McpPlace = 'chat' | 'ask' | 'edit' | 'build'

export interface McpSandbox {
  /** Folders of the person's it may use, beside its own. */
  folders: McpFolder[]
  /** It reaches the internet, but not this computer or the local network. */
  internet: boolean
}

export interface McpFolder {
  path: string
  /** It may change what is in there, not only read it. */
  write: boolean
}

export interface McpServerState {
  id: string
  name: string
  status: 'stopped' | 'downloading' | 'starting' | 'ready' | 'failed'
  error: string | null
  tools: ToolDefinition[]
  /** What the server calls itself, which may differ from the configured name. */
  serverName: string | null
  /** Recent stderr, where these servers report their problems. */
  log: string[]
  /** The package a server in the sandbox is run from, at the one version that was downloaded. */
  package: { name: string; version: string } | null
}

/**
 * Whether there is a newer Lowerbeam. A release is announced, not downloaded.
 * `unsupported` is a build that never checks, and `store` is the Microsoft
 * Store's, which the Store updates.
 */
export interface UpdateState {
  phase: 'unsupported' | 'store' | 'idle' | 'checking' | 'available' | 'error'
  version: string | null
  /** The release's page. */
  url: string | null
  error: string | null
  /** Whether checks are on; the setting, carried here so one call answers both. */
  enabled?: boolean
}

/** What the app keeps on disk, by kind, for Data in the settings. */
export interface DataUsage {
  /** The folder it all lives in. */
  path: string
  conversations: { count: number; bytes: number }
  /** Coding runs' journals, the model's words, command outputs and measurements. */
  runs: { count: number; bytes: number }
  /** Copies of projects that edit and run modes work in. */
  workspaces: { count: number; bytes: number }
  /** Long chats' server slots, saved when you left them. */
  slots: { count: number; bytes: number }
  /** Official llama.cpp builds downloaded into the data folder. */
  llamaCpp: { bytes: number }
  /** Everything the app keeps, the window's browser storage beside the folder included. */
  total: number
  /** Workspace copies and command outputs of runs finished longer ago than this are removed on start; null keeps them. */
  retentionDays: number | null
}

/** What the app knows about itself, for About in the settings. */
export interface AboutView {
  name: string
  version: string
  electron: string
  chrome: string
  node: string
}

/** A link that was not opened: it leads to this computer or the local network. */
export interface HeldLink {
  url: string
  why: string
}

/** Configuration and live state together, so the editor never shows one without the other. */
export interface McpSnapshot {
  configs: McpServerConfig[]
  states: McpServerState[]
}

/** A tool the model may call, as the UI lists it and the API declares it. */
export interface ToolDefinition {
  name: string
  /** Short name for the settings list. */
  label: string
  /** Built-in tools run when the model calls them. An MCP tool waits for the person. */
  source?: 'builtin' | 'mcp'
  description: string
  parameters: {
    type: 'object'
    /** `type` is always there. An MCP tool can say more: the values allowed, what a list holds, an object's own properties. */
    properties: Record<string, { type: string; description?: string; [more: string]: unknown }>
    required?: string[]
  }
}

export interface ToolSource {
  title: string
  /** Empty for a document. */
  url: string
  /** A document in the chosen folder, in place of an address. */
  file?: string
}

/** The folder that Search documents looks in. */
export interface DocumentsView {
  folder: string | null
  /** Those that can be searched. */
  documents: number
  reading: boolean
  /** PDFs this window has to read. */
  waiting: number
  /** The folder is not there, as when its disk was unplugged. */
  missing: boolean
  /** There is more in it than is searched. */
  full: boolean
  problems: Array<{ file: string; why: string }>
  moreProblems: number
}

/** A PDF for the window to read, in base64. */
export interface DocumentsPdf {
  file: string
  /** When it was changed, and its size. */
  stamp: [number, number]
  data: string
}

export interface ToolResult {
  ok: boolean
  /**
   * One line describing what happened, kept in the conversation after the full
   * content has been dropped — otherwise every later turn re-sends every page
   * ever fetched and the context fills with history nobody is reading.
   */
  summary: string
  content: string
  sources?: ToolSource[]
}

/** A tool call as it appears in a conversation. */
export interface ToolCallView {
  id: string
  name: string
  argumentsJson: string
  summary?: string
  ok?: boolean
  sources?: ToolSource[]
  /** Full result text, dropped once the model has answered from it. */
  content?: string
  /** Roughly how many tokens the full result occupied. */
  approxTokens?: number
  /** Why Lowerbeam had the model make this call, when it was not the model's idea. */
  reason?: string
  /** Set while chat is waiting for the person to allow an MCP call. Not stored. */
  awaiting?: boolean
}

/** What has actually been measured about this machine. */
export interface MachineProfileView {
  gpuBytesPerSecond: number | null
  cpuBytesPerSecond: number | null
  ceilingTokensPerSecond: number | null
  gpuSamples: number
  cpuSamples: number
  vramBytes: number
  ramBytes: number
  /** True when the CPU figure is a stand-in rather than a measurement. */
  cpuAssumed: boolean
}

export interface BenchProgress {
  current: number
  total: number
  stage: string
}

/**
 * What to sweep. Empty arrays mean "leave llama.cpp's default alone"; several
 * values in one array expand into every combination.
 */
export interface BenchRequest {
  modelPath: string
  nPrompt: number
  nGen: number
  repetitions: number
  gpuLayers: number[]
  threads: number[]
  cacheTypes: string[]
  flashAttn: string[]
  ubatch: number[]
}

/** A benchmark run, as the renderer sees it. */
export interface BenchRunView {
  id: string
  request: BenchRequest
  results: BenchResult[]
  progress: BenchProgress | null
  state: 'running' | 'done' | 'failed'
  error: string | null
  startedAt: number
  finishedAt: number | null
  /**
   * Bytes of a half-finished transfer still on disk, checked when the list is
   * read rather than remembered — a later attempt may have completed the file,
   * or it may have been deleted by hand.
   */
  partialBytes?: number
  /** True when the finished file is present on disk. */
  onDisk?: boolean
}

/** How well a model is expected to run on this machine. */
export type FitVerdict =
  /** Every layer fits in VRAM. */
  | 'full'
  /**
   * A mixture of experts: attention on the GPU, experts in system RAM.
   * Usable on a small card. Not the same as a dense model split across both.
   */
  | 'hybrid'
  /** Some layers fit; the rest run on CPU, which is far slower. */
  | 'partial'
  /** No graphics card does the work, and the computer's memory holds it. */
  | 'memory'
  /** Nothing meaningful fits in VRAM, or the file is larger than VRAM and RAM together. */
  | 'cpu'
  /** The header could not be read, so no claim is made. */
  | 'unknown'

export type Comfort = 'fast' | 'comfortable' | 'slow' | 'painful' | 'unknown'

export interface RemoteFit {
  file: string
  verdict: FitVerdict
  /** Estimated VRAM for a full offload at a 4k context, in MiB. */
  totalMiB: number | null
  maxGpuLayers: number | null
  note: string | null
  /** Predicted generation speed on this machine, once calibrated. */
  tokensPerSecond: number | null
  comfort: Comfort
  /** Mixture of experts: reads far less per token than its size implies. */
  moe: boolean
  /** Where the weights would have to live: 'gpu', 'hybrid-moe', 'partial', 'cpu', 'wont-load'. */
  placement: string
  speedNotes: string[]
}

/** A repository at a glance. The fits are of the one model it is about, in each of its sizes. */
export interface RepoLook {
  files: HfFile[]
  fits: RemoteFit[]
}

export type DownloadState = 'queued' | 'running' | 'done' | 'failed' | 'cancelled'

export interface DownloadJob {
  id: string
  repo: string
  file: string
  expectedBytes: number
  receivedBytes: number
  state: DownloadState
  error: string | null
  /** Absolute path of the finished file; the first part of a split model. */
  modelPath: string | null
  startedAt: number
  finishedAt: number | null
  /**
   * Bytes of a half-finished transfer still on disk, checked when the list is
   * read rather than remembered — a later attempt may have completed the file,
   * or it may have been deleted by hand.
   */
  partialBytes?: number
  /** True when the finished file, or every part of it, is present on disk. */
  onDisk?: boolean
  /** Where each file of this download goes. Absent on downloads made before 0.21. */
  files?: string[]
  /** Where each is kept until it is complete. */
  partialFiles?: string[]
  /** The commit of the repository it came from. */
  revision?: string
}

/** A remembered, known-good launch configuration for one model. */
export interface LaunchProfileView {
  key: string
  modelPath: string
  modelName: string
  config: Omit<LaunchConfig, 'modelPath'>
  lastUsedAt: number
  loadMs: number | null
  actualContext: number | null
}

export interface ChatSettingsView {
  temperature: number
  topP: number
  topK: number
  minP: number
  repeatPenalty: number
  maxTokens: number
}

export interface CompactionView {
  summary: string
  throughMessageId: string
  /** The user's own turns from the summarised range, kept word for word. */
  userMessages: string[]
  messageCount: number
  at: number
}

export interface ChatMessageView {
  id: string
  role: 'system' | 'user' | 'assistant'
  content: string
  /** Data URLs for images attached to a user turn. */
  images?: string[]
  /** The day a user turn was sent, for the model. Not shown. */
  day?: string
  /** Tool calls the assistant made on this turn, with what came back. */
  toolCalls?: ToolCallView[]
  /** The server's own token counts for the request that produced this turn. */
  usage?: { promptTokens: number; predictedTokens: number; cacheTokens?: number }
  /** Generation ended because the window filled, not because the model was done. */
  ranOutOfContext?: boolean
  createdAt: number
  model?: string
  tokensPerSecond?: number
  reasoning?: string
  /** How long it wrote its reasoning, in every round together. */
  thoughtMs?: number
  stopped?: boolean
  error?: string
}

export interface ConversationView {
  id: string
  title: string
  createdAt: number
  updatedAt: number
  systemPrompt: string
  messages: ChatMessageView[]
  settings: ChatSettingsView
  /** Tool names enabled for this conversation. */
  tools: string[]
  /** Stands in for the oldest messages once they no longer fit; null until then. */
  compaction: CompactionView | null
  /** Whether to compact on its own when the window is nearly full. */
  autoCompact: boolean
  /** What replies must be: free text, JSON matching a schema, or text matching a grammar. */
  output?: OutputSetting
}

export interface ConversationSummaryView {
  id: string
  title: string
  createdAt: number
  updatedAt: number
  messageCount: number
  preview: string
}

/** A conversation a search found, with the line where it matched. */
export interface ConversationSearchHitView extends ConversationSummaryView {
  where: 'title' | 'message'
  snippet: string
}

/** A saved system prompt, to start a conversation from. */
export interface PromptPreset {
  id: string
  name: string
  text: string
}

export interface IpcResult<T> {
  ok: true
  value: T
}
export interface IpcFailure {
  ok: false
  error: string
}
export type IpcResponse<T> = IpcResult<T> | IpcFailure
