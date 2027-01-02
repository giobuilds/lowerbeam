import type {
  AboutView,
  BinaryInfo,
  BinarySelection,
  ConversationSummaryView,
  ConversationView,
  DataUsage,
  DownloadJob,
  FitSuggestion,
  GpuDevice,
  GpuSensor,
  DictationView,
  DocumentsView,
  GraphicsView,
  RunsOn,
  HealthCheckResult,
  HfFile,
  HfModel,
  IpcResponse,
  LaunchConfig,
  LaunchProfileView,
  LlamaUpdateView,
  LocalApiSettings,
  LogLine,
  MachineProfileView,
  IncludedLlama,
  ManagedBuild,
  McpServerConfig,
  McpSnapshot,
  ModelEntryView,
  PromptPreset,
  RemoteFit,
  RouterLaunch,
  RouterPlanView,
  ServedModel,
  ServerStatus,
  SetupView,
  SpeculationMeasure,
  ToolDefinition,
  ToolResult,
  UpdateState,
  VramPlanView
} from '@shared/types.js'
import { DEFAULT_LOCAL_API } from '@shared/types.js'
import type { Effort } from '@shared/effort.js'
import type { ThemeChoice } from '@shared/theme.js'
import { EMPTY_MEMORY_NOTES, normalizeMemoryNotes, type MemoryNotes } from '@shared/memoryNote.js'
import type { NetworkView } from '@shared/network.js'
import type { Frame } from '@shared/shortcuts.js'
import type {
  ApplyResult,
  ChangeSet,
  CodingRunSummary,
  CodingStartRequest,
  GitState,
  JournalEvent
} from '@shared/coding.js'
import { DEFAULT_TERMS } from '@shared/coding.js'
import type { CapabilityStatus, MeasureProgress } from '@shared/capability.js'
import type { Evidence } from '@shared/evidence.js'
import { unwrapBridge, type LlamaGuiApi } from '@shared/llamaApi.js'

/**
 * Stand-in for a shell method Rust has not registered yet.
 *
 * The page always talks to `window.llama`. The Tauri adapter implements that
 * object; this mock answers with a canned success and a no-op unsubscribe so
 * every tab can still paint. Nothing here starts llama-server, touches disk,
 * or reaches the network.
 */

const DEFAULT_CHAT_SETTINGS = {
  temperature: 0.8,
  topP: 0.95,
  topK: 40,
  minP: 0.05,
  repeatPenalty: 1.1,
  maxTokens: -1
}

const MISSING_BINARY: BinaryInfo = {
  path: '',
  kind: 'unified',
  argvPrefix: [],
  version: 'not found',
  flags: [],
  flagDocs: [],
  flashAttnStyle: 'bare',
  devices: [],
  label: 'no llama.cpp found'
}

const GRAPHICS: GraphicsView = { devices: [], shared: false, uses: 'graphics', test: null, testing: false }

const SETUP: SetupView = { due: false, processor: null, ramBytes: 0, system: 'Linux' }

const DOCUMENTS: DocumentsView = { folder: null, documents: 0, reading: false, waiting: 0, missing: false, full: false, problems: [], moreProblems: 0 }

const DICTATION: DictationView = {
  model: 'Qwen3-ASR 0.6B',
  ready: false,
  downloading: false,
  size: 1019142080,
  received: 0,
  talk: 0,
  phase: 'idle',
  level: 0,
  seconds: 0,
  error: null
}

const STOPPED: ServerStatus = {
  phase: 'stopped',
  pid: null,
  port: null,
  config: null,
  loadStage: null,
  startedAt: null,
  error: null,
  exitCode: null,
  readyAt: null,
  adopted: false,
  contextPerSlot: null,
  modalities: null,
  supportsTools: false,
  apiKey: null,
  lan: false,
  router: null
}

const EMPTY_USAGE: DataUsage = {
  path: '',
  conversations: { count: 0, bytes: 0 },
  runs: { count: 0, bytes: 0 },
  workspaces: { count: 0, bytes: 0 },
  slots: { count: 0, bytes: 0 },
  llamaCpp: { bytes: 0 },
  total: 0,
  retentionDays: null
}

const FRAME: Frame = { look: 'neutral', chosen: 'auto', edged: true, mica: false, maximized: false, fullscreen: false }

const IDLE_UPDATE: UpdateState = {
  phase: 'unsupported',
  version: null,
  url: null,
  error: null,
  enabled: false
}

const LLAMA_UPDATE: LlamaUpdateView = {
  enabled: false,
  offerTag: null,
  rollbackTag: null
}

const MACHINE: MachineProfileView = {
  gpuBytesPerSecond: null,
  cpuBytesPerSecond: null,
  ceilingTokensPerSecond: null,
  gpuSamples: 0,
  cpuSamples: 0,
  vramBytes: 0,
  ramBytes: 0,
  cpuAssumed: true
}

const EMPTY_PLAN: VramPlanView = {
  offloadedLayers: 0,
  totalLayers: 0,
  weightsMiB: 0,
  kvCacheMiB: 0,
  computeMiB: 0,
  backendOverheadMiB: 0,
  totalMiB: 0,
  freeMiB: null,
  fits: null,
  maxGpuLayers: null,
  contextPerSlot: 0,
  slots: 1,
  moeBlocks: null,
  expertsOnCpuMiB: 0,
  notes: ['Tauri Phase 0 mock: the planner is not wired yet.'],
  speculationMiB: 0,
  projectorMiB: 0,
  cacheTypeK: 'f16',
  cacheTypeV: 'f16',
  kvCacheAuto: false
}

const EMPTY_ROUTER_PLAN: RouterPlanView = {
  models: [],
  worstCase: [],
  worstCaseMiB: 0,
  freeMiB: null,
  fits: null
}

const EMPTY_SPEC: SpeculationMeasure = {
  mode: 'off',
  modelPath: '',
  draftModelPath: null,
  without: {
    code: 0,
    prose: 0,
    codeDrafted: 0,
    codeAccepted: 0,
    proseDrafted: 0,
    proseAccepted: 0,
    drafted: 0,
    accepted: 0,
    context: 0
  },
  with: {
    code: 0,
    prose: 0,
    codeDrafted: 0,
    codeAccepted: 0,
    proseDrafted: 0,
    proseAccepted: 0,
    drafted: 0,
    accepted: 0,
    context: 0
  },
  measuredAt: 0
}

/** Build the success envelope, then unwrap it the same way the Electron preload does. */
function canned<T>(value: T): T {
  const res: IpcResponse<T> = { ok: true, value }
  return unwrapBridge(res)
}

function unsubscribe(): () => void {
  return () => {}
}

function now(): number {
  return Date.now()
}

function summaryOf(conversation: ConversationView): ConversationSummaryView {
  const last = conversation.messages[conversation.messages.length - 1]
  return {
    id: conversation.id,
    title: conversation.title,
    createdAt: conversation.createdAt,
    updatedAt: conversation.updatedAt,
    messageCount: conversation.messages.length,
    preview: last?.content.slice(0, 80) ?? ''
  }
}

export function createLlamaMock(): LlamaGuiApi {
  let theme: ThemeChoice = 'system'
  let memory: MemoryNotes = { ...EMPTY_MEMORY_NOTES }
  let network: NetworkView = { offline: false, active: [] }
  let localApi: LocalApiSettings = { ...DEFAULT_LOCAL_API }
  let searchBackend = ''
  let presets: PromptPreset[] = []
  let mcp: McpSnapshot = { configs: [], states: [] }
  const conversations = new Map<string, ConversationView>()
  let chatSeq = 0

  const selection = (): BinarySelection =>
    canned({ binary: MISSING_BINARY, binaries: [] })

  return {
    server: {
      status: async () => canned(STOPPED),
      start: async (_config: LaunchConfig) => canned(STOPPED),
      startRouter: async (_launch: RouterLaunch) => canned(STOPPED),
      ensureModel: async (_id: string | null): Promise<ServedModel> =>
        canned({
          id: '',
          modelPath: '',
          state: 'unloaded',
          contextPerSlot: null,
          supportsTools: false,
          modalities: null
        }),
      stop: async () => canned(STOPPED),
      lastDue: async () => canned(false),
      onStatus: (_cb) => unsubscribe()
    },
    logs: {
      since: async (_afterSeq: number): Promise<LogLine[]> => canned([]),
      onChanged: (_cb) => unsubscribe()
    },
    binary: {
      info: async () => canned(MISSING_BINARY),
      list: async () => canned([] as BinaryInfo[]),
      select: async (_path: string) => canned(MISSING_BINARY),
      healthCheck: async (_modelPath: string, _gpuLayers: number): Promise<HealthCheckResult> =>
        canned({
          binaryPath: '',
          ok: false,
          steps: [],
          error: 'Tauri Phase 0 mock: llama.cpp is not supervised yet.',
          tokensPerSecond: null,
          checkedAt: now()
        }),
      devices: async (): Promise<GpuDevice[]> => canned([])
    },
    gpu: {
      sensors: async (): Promise<GpuSensor[]> => canned([])
    },
    setup: {
      state: async () => canned(SETUP),
      done: async () => canned(null)
    },
    dictation: {
      state: async () => canned(DICTATION),
      start: async () => canned(DICTATION),
      stop: async () => canned(null),
      cancel: async () => canned(null),
      download: async () => canned(DICTATION),
      cancelDownload: async () => canned(null),
      remove: async () => canned(DICTATION),
      onChanged: (_cb) => unsubscribe(),
      onText: (_cb) => unsubscribe()
    },
    documents: {
      state: async () => canned(DOCUMENTS),
      choose: async () => canned(DOCUMENTS),
      forget: async () => canned(DOCUMENTS),
      open: async (_file: string) => canned(null),
      nextPdf: async () => canned(null),
      pdfText: async (_file, _stamp, _pages, _problem) => canned(null),
      onChanged: (_cb) => unsubscribe()
    },
    graphics: {
      state: async () => canned(GRAPHICS),
      test: async (_modelPath: string) => canned(GRAPHICS),
      cancel: async () => canned(null),
      use: async (choice: RunsOn) => canned({ ...GRAPHICS, uses: choice }),
      onStep: (_cb) => unsubscribe()
    },
    official: {
      managed: async (): Promise<ManagedBuild | null> => canned(null),
      bundled: async (): Promise<IncludedLlama | null> => canned(null),
      install: async () => selection(),
      cancel: async () => canned(null),
      open: async () => canned(null),
      remove: async () => selection(),
      pick: async (): Promise<BinarySelection | null> => canned(null),
      onProgress: (_cb) => unsubscribe(),
      update: async () => canned(LLAMA_UPDATE),
      setUpdate: async (_choice: 'on' | 'off') => canned(LLAMA_UPDATE),
      installUpdate: async () => selection(),
      restoreUpdate: async () => selection(),
      onUpdate: (_cb) => unsubscribe()
    },
    models: {
      list: async (): Promise<ModelEntryView[]> => canned([]),
      rescan: async (): Promise<ModelEntryView[]> => canned([]),
      remove: async (_path: string) => canned({ freedBytes: 0 }),
      fit: async (_modelPath: string): Promise<FitSuggestion | null> => canned(null),
      plan: async () => canned(EMPTY_PLAN),
      planRouter: async (_launch: RouterLaunch) => canned(EMPTY_ROUTER_PLAN),
      measureSpeculation: async (_config: LaunchConfig) => canned(EMPTY_SPEC),
      onMeasureSpeculationProgress: (_cb) => unsubscribe()
    },
    downloads: {
      search: async (_query: string, _chatOnly = true): Promise<HfModel[]> => canned([]),
      files: async (_repo: string): Promise<HfFile[]> => canned([]),
      fit: async (_repo: string): Promise<RemoteFit[]> => canned([]),
      look: async (_repo: string) => canned({ files: [], fits: [] }),
      start: async (repo: string, file: string, expectedBytes: number): Promise<DownloadJob> =>
        canned({
          id: 'mock-download',
          repo,
          file,
          expectedBytes,
          receivedBytes: 0,
          state: 'cancelled',
          error: 'Tauri Phase 0 mock: downloads are not wired yet.',
          modelPath: null,
          startedAt: now(),
          finishedAt: now()
        }),
      cancel: async (_id: string) => canned(null),
      forget: async (_id: string) => canned(null),
      clearFinished: async () => canned(null),
      list: async (): Promise<DownloadJob[]> => canned([]),
      onChanged: (_cb) => unsubscribe()
    },
    frame: {
      state: async () => canned(FRAME),
      act: async () => canned(null),
      setLook: async (chosen) => canned({ ...FRAME, chosen, look: chosen === 'auto' ? FRAME.look : chosen })
    },
    machine: {
      profile: async () => canned(MACHINE)
    },
    bench: {
      start: async () =>
        canned({
          id: 'mock-bench',
          state: 'failed' as const,
          request: {
            modelPath: '',
            nPrompt: 0,
            nGen: 0,
            repetitions: 0,
            gpuLayers: [],
            threads: [],
            cacheTypes: [],
            flashAttn: [],
            ubatch: []
          },
          progress: null,
          results: [],
          error: 'Tauri Phase 0 mock: llama-bench is not wired yet.',
          startedAt: now(),
          finishedAt: now()
        }),
      cancel: async () => canned(null),
      state: async () => canned(null),
      onChanged: (_cb) => unsubscribe()
    },
    profiles: {
      get: async (_modelPath: string): Promise<LaunchProfileView | null> => canned(null),
      list: async (): Promise<LaunchProfileView[]> => canned([]),
      forget: async (_modelPath: string) => canned(null),
      shared: async (): Promise<unknown> => canned({ profiles: [] }),
      confirm: async (): Promise<number | null> => canned(null)
    },
    app: {
      about: async (): Promise<AboutView> =>
        canned({
          name: 'Lowerbeam',
          version: '0.19.0-tauri-phase0',
          electron: 'Tauri',
          chrome: 'WebKitGTK',
          node: 'none'
        })
    },
    update: {
      state: async () => canned(IDLE_UPDATE),
      check: async () => canned(IDLE_UPDATE),
      setEnabled: async (_on: boolean) => canned(IDLE_UPDATE),
      onChanged: (_cb) => unsubscribe()
    },
    slots: {
      prepare: async (_conversationId: string) => canned(null),
      leave: async (_conversationId: string, _tokens: number) => canned(false),
      report: async (_conversationId: string, _cacheTokens: number) => canned(null)
    },
    data: {
      usage: async () => canned(EMPTY_USAGE),
      deleteRuns: async () => canned(EMPTY_USAGE),
      deleteConversations: async () => {
        conversations.clear()
        return canned(EMPTY_USAGE)
      },
      deleteAll: async () => {
        conversations.clear()
        return canned(null)
      },
      erased: async () => canned(null),
      setRetention: async (_days: number | null) => canned(EMPTY_USAGE)
    },
    coding: {
      pickProject: async (): Promise<string | null> => canned(null),
      pickReadRoot: async (): Promise<string | null> => canned(null),
      start: async (req: CodingStartRequest): Promise<CodingRunSummary> =>
        canned({
          id: 'mock-run',
          conversationId: req.conversationId ?? 'mock-run',
          task: req.task,
          projectRoot: req.projectRoot,
          mode: req.mode,
          appliedAt: null,
          model: req.model ?? '',
          startedAt: now(),
          finishedAt: now(),
          outcome: 'cancelled',
          answer: '',
          rounds: 0,
          denials: 0,
          grant: req.grant ?? DEFAULT_TERMS
        }),
      cancel: async (_runId: string) => canned(null),
      compact: async (_runId: string) => canned(null),
      decide: async (_runId: string, _approval: number, _allow: boolean) => canned(null),
      list: async () => canned({ runs: [] as CodingRunSummary[], lastProject: null }),
      get: async (_runId: string): Promise<JournalEvent[]> => canned([]),
      changes: async (_runId: string): Promise<ChangeSet | null> => canned(null),
      apply: async (): Promise<ApplyResult> => canned({ applied: [], conflicts: [] }),
      git: async (_runId: string): Promise<GitState | null> => canned(null),
      undo: async (): Promise<ApplyResult> => canned({ applied: [], conflicts: [] }),
      discard: async (_runId: string) => canned(null),
      remove: async (_runId: string) => canned(null),
      sandbox: async () =>
        canned({
          ok: false,
          reason: 'Tauri Phase 0 mock: coding is not wired yet.',
          toolchain: '',
          servers: false
        }),
      capability: async (_model?: string | null): Promise<CapabilityStatus> => canned({ state: 'none' }),
      capabilityOf: async (_modelPath: string): Promise<CapabilityStatus> => canned({ state: 'none' }),
      evidence: async (_runId: string): Promise<Evidence | null> => canned(null),
      checkBaseline: async (_runId: string): Promise<Evidence | null> => canned(null),
      measure: async (_model?: string | null): Promise<MeasureProgress> =>
        canned({
          state: 'cancelled',
          sha256: '',
          model: '',
          done: 0,
          total: 0,
          current: null,
          tasks: [],
          startedAt: now(),
          error: null
        }),
      cancelMeasure: async () => canned(null),
      measureState: async (): Promise<MeasureProgress | null> => canned(null),
      onMeasure: (_cb) => unsubscribe(),
      onEvent: (_cb) => unsubscribe(),
      onRunsChanged: (_cb) => unsubscribe()
    },
    reader: {
      open: async (url: string) => {
        window.open(url, '_blank', 'noopener,noreferrer')
        return canned(null)
      },
      openExternal: async (url: string) => {
        // The shell's new-window handler opens http(s) outside the app and
        // refuses to spawn a second Lowerbeam window.
        if (/^https?:\/\//i.test(url)) window.open(url, '_blank', 'noopener,noreferrer')
        return canned(null)
      }
    },
    mcp: {
      list: async () => canned(mcp),
      save: async (servers: McpServerConfig[]) => {
        mcp = { configs: servers, states: [] }
        return canned(mcp)
      },
      checkUpdate: async (_id: string): Promise<string | null> => canned(null),
      update: async (_id: string, _version: string) => canned(mcp),
      onChanged: (_cb) => unsubscribe()
    },
    search: {
      getBackend: async () => canned(searchBackend),
      setBackend: async (url: string) => {
        searchBackend = url
        return canned(searchBackend)
      }
    },
    tools: {
      list: async (): Promise<ToolDefinition[]> => canned([]),
      run: async (name: string): Promise<ToolResult> =>
        canned({
          ok: false,
          summary: `${name} is not available in the Tauri Phase 0 mock.`,
          content: ''
        })
    },
    chat: {
      list: async () => canned([...conversations.values()].map(summaryOf)),
      get: async (id: string) => canned(conversations.get(id) ?? null),
      create: async (systemPrompt?: string, tools?: string[]) => {
        chatSeq += 1
        const created: ConversationView = {
          id: `mock-chat-${chatSeq}`,
          title: 'New chat',
          createdAt: now(),
          updatedAt: now(),
          systemPrompt: systemPrompt ?? '',
          messages: [],
          settings: { ...DEFAULT_CHAT_SETTINGS },
          tools: tools ?? [],
          compaction: null,
          autoCompact: true
        }
        conversations.set(created.id, created)
        return canned(created)
      },
      save: async (conversation: ConversationView) => {
        conversations.set(conversation.id, conversation)
        return canned(conversation)
      },
      remove: async (id: string) => {
        conversations.delete(id)
        return canned(null)
      },
      search: async (_query: string) => canned([]),
      export: async (_id: string, _format: 'md' | 'json'): Promise<string | null> => canned(null),
      ask: async (_request: unknown): Promise<number> => canned(0),
      saveFile: async (_name: string, _content: string): Promise<string | null> => canned(null),
      savePdf: async (_name: string, _html: string): Promise<string | null> => canned(null)
    },
    localApi: {
      get: async () => canned(localApi),
      set: async (api: LocalApiSettings) => {
        localApi = api
        return canned(localApi)
      },
      lanAddresses: async (): Promise<string[]> => canned([])
    },
    presets: {
      list: async () => canned(presets),
      save: async (next: PromptPreset[]) => {
        presets = next
        return canned(presets)
      }
    },
    settings: {
      theme: async () => canned(theme),
      setTheme: async (choice: ThemeChoice) => {
        theme = choice
        return canned(theme)
      },
      memory: async () => canned({ ...memory }),
      setMemory: async (notes: MemoryNotes) => {
        memory = normalizeMemoryNotes(notes)
        return canned({ ...memory })
      },
      startLast: async () => canned(true),
      setStartLast: async (on: boolean) => canned(on),
      effort: async () => canned<Effort>('auto'),
      setEffort: async (effort: Effort) => canned(effort)
    },
    network: {
      get: async () => canned(network),
      setOffline: async (offline: boolean) => {
        network = { offline, active: [] }
        return canned(network)
      },
      onChanged: (_cb) => unsubscribe()
    },
    dialog: {
      pickModelFile: async (): Promise<string | null> => canned(null),
      pickModelDir: async (): Promise<string | null> => canned(null)
    }
  }
}

