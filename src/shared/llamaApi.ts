import type { Effort } from './effort.js'
import type { ThemeChoice } from './theme.js'
import type { MemoryNotes } from './memoryNote.js'
import type { NetworkView } from './network.js'
import type { Frame, LookChoice, WindowAct } from './shortcuts.js'
import type {
  ApplyOptions,
  ApplyResult,
  ChangeSet,
  CodingRunSummary,
  CodingStartRequest,
  GitState,
  JournalEvent
} from './coding.js'
import type { CapabilityStatus, MeasureProgress } from './capability.js'
import type { Evidence } from './evidence.js'
import type {
  AboutView,
  BenchRequest,
  BenchRunView,
  BinaryInfo,
  BinarySelection,
  ConversationSearchHitView,
  ConversationSummaryView,
  ConversationView,
  DataUsage,
  DownloadJob,
  FitSuggestion,
  GpuDevice,
  DictationView,
  DocumentsPdf,
  DocumentsView,
  GraphicsView,
  RunsOn,
  GpuSensor,
  HeldLink,
  HealthCheckResult,
  HfFile,
  HfModel,
  IpcResponse,
  LaunchConfig,
  LaunchProfileView,
  LlamaDownloadProgress,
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
  RepoLook,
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
} from './types.js'

/**
 * What the page can ask the shell to do.
 *
 * The same object is `window.llama` in the Tauri window. The page never
 * imports `@tauri-apps/api` from UI code; it calls this and gets a value
 * back, or a thrown `Error` whose message is the shell's `error` string.
 *
 * On the wire every call is an `IpcResponse`: `{ ok: true, value }` or
 * `{ ok: false, error }`. Each shell adapter unwraps that envelope, so a
 * failure still arrives as a rejection and a success as the value itself.
 * A subscription returns a function that removes the listener.
 */

export type Unsubscribe = () => void

/** The one Tauri command Phase 1 actually registers. Later phases add the rest. */
export const SHELL_INFO_COMMAND = 'shell_info'

/**
 * Answer to `shell_info`. The page uses it to show which shell is running;
 * the fields are the proof the invoke went to Rust and came back.
 */
export interface ShellInfo {
  shell: string
  version: string
  tauri: string
  webview: string
  runtime: string
  ping: string
}

/** VRAM plan inputs. The shell picks the launch; the page does not invent flags. */
export interface ModelPlanRequest {
  modelPath: string
  gpuLayers: number
  contextSize: number
  cacheTypeK: string
  cacheTypeV: string
  parallel: number
  cpuMoeLayers?: number
  speculative?: string
  draftModelPath?: string | null
  mmprojPath?: string | null
  mmprojOffload?: boolean
  /** When true, the wanted context is the model's trained length. */
  autoFit?: boolean
}

export interface LlamaGuiApi {
  server: {
    status: () => Promise<ServerStatus>
    start: (config: LaunchConfig) => Promise<ServerStatus>
    startRouter: (launch: RouterLaunch) => Promise<ServerStatus>
    ensureModel: (id: string | null) => Promise<ServedModel>
    stop: () => Promise<ServerStatus>
    /** Whether to start the model used last, now that the app has opened. True once. */
    lastDue: () => Promise<boolean>
    onStatus: (cb: (status: ServerStatus) => void) => Unsubscribe
  }
  logs: {
    since: (afterSeq: number) => Promise<LogLine[]>
    onChanged: (cb: () => void) => Unsubscribe
  }
  binary: {
    info: () => Promise<BinaryInfo>
    list: () => Promise<BinaryInfo[]>
    select: (path: string) => Promise<BinaryInfo>
    healthCheck: (modelPath: string, gpuLayers: number) => Promise<HealthCheckResult>
    devices: () => Promise<GpuDevice[]>
  }
  gpu: {
    sensors: () => Promise<GpuSensor[]>
  }
  /** The first-run setup. Its screens use the other groups for what they do. */
  setup: {
    state: () => Promise<SetupView>
    /** Gone through or skipped: it does not open by itself again. */
    done: () => Promise<null>
  }
  /** Writes down what is said. The microphone is on between `start` and `stop`, and at no other time. */
  dictation: {
    state: () => Promise<DictationView>
    start: () => Promise<DictationView>
    /** The microphone goes off. What was said until then is still written down. */
    stop: () => Promise<null>
    /** The microphone goes off, and what is not written down yet is forgotten. */
    cancel: () => Promise<null>
    download: () => Promise<DictationView>
    cancelDownload: () => Promise<null>
    /** Deletes the speech model from this computer. */
    remove: () => Promise<DictationView>
    onChanged: (cb: (view: DictationView) => void) => Unsubscribe
    onText: (cb: (text: string) => void) => Unsubscribe
  }
  /** The person's own documents, for a chat to search. The app reads all but the PDFs, which this window does. */
  documents: {
    state: () => Promise<DocumentsView>
    /** Asks the person for the folder. */
    choose: () => Promise<DocumentsView>
    forget: () => Promise<DocumentsView>
    open: (file: string) => Promise<null>
    nextPdf: () => Promise<DocumentsPdf | null>
    pdfText: (file: string, stamp: [number, number], pages: string[], problem: string | null) => Promise<null>
    onChanged: (cb: (view: DocumentsView) => void) => Unsubscribe
  }
  graphics: {
    state: () => Promise<GraphicsView>
    /** Run the model on the integrated graphics and on the processor, and use the faster. Takes up to a few minutes. */
    test: (modelPath: string) => Promise<GraphicsView>
    cancel: () => Promise<null>
    use: (choice: RunsOn) => Promise<GraphicsView>
    onStep: (cb: (step: RunsOn) => void) => Unsubscribe
  }
  official: {
    managed: () => Promise<ManagedBuild | null>
    /** The path of the llama.cpp that comes with the app. Null in every version but the Microsoft Store's. */
    bundled: () => Promise<IncludedLlama | null>
    install: (choice: { backend: 'vulkan' | 'cpu'; channel: 'pinned' | 'newest' }) => Promise<BinarySelection>
    cancel: () => Promise<null>
    open: () => Promise<null>
    remove: () => Promise<BinarySelection>
    pick: () => Promise<BinarySelection | null>
    onProgress: (cb: (progress: LlamaDownloadProgress) => void) => Unsubscribe
    update: () => Promise<LlamaUpdateView>
    setUpdate: (choice: 'on' | 'off') => Promise<LlamaUpdateView>
    installUpdate: () => Promise<BinarySelection>
    restoreUpdate: () => Promise<BinarySelection>
    onUpdate: (cb: (view: LlamaUpdateView) => void) => Unsubscribe
  }
  models: {
    list: () => Promise<ModelEntryView[]>
    rescan: () => Promise<ModelEntryView[]>
    remove: (path: string) => Promise<{ freedBytes: number }>
    fit: (modelPath: string) => Promise<FitSuggestion | null>
    plan: (req: ModelPlanRequest) => Promise<VramPlanView>
    planRouter: (launch: RouterLaunch) => Promise<RouterPlanView>
    measureSpeculation: (config: LaunchConfig) => Promise<SpeculationMeasure>
    onMeasureSpeculationProgress: (cb: (step: string) => void) => Unsubscribe
  }
  downloads: {
    search: (query: string, chatOnly?: boolean) => Promise<HfModel[]>
    files: (repo: string) => Promise<HfFile[]>
    fit: (repo: string) => Promise<RemoteFit[]>
    /** Enough for a line in a list of results, with one listing and the start of one file. */
    look: (repo: string) => Promise<RepoLook>
    start: (repo: string, file: string, expectedBytes: number) => Promise<DownloadJob>
    cancel: (id: string) => Promise<null>
    forget: (id: string) => Promise<null>
    clearFinished: () => Promise<null>
    list: () => Promise<DownloadJob[]>
    onChanged: (cb: (job: DownloadJob) => void) => Unsubscribe
  }
  /** The window around the page. */
  frame: {
    state: () => Promise<Frame>
    act: (action: WindowAct) => Promise<null>
    setLook: (look: LookChoice) => Promise<Frame>
  }
  machine: {
    profile: () => Promise<MachineProfileView>
  }
  bench: {
    start: (request: BenchRequest) => Promise<BenchRunView>
    cancel: () => Promise<null>
    state: () => Promise<BenchRunView | null>
    onChanged: (cb: (run: BenchRunView) => void) => Unsubscribe
  }
  profiles: {
    get: (modelPath: string) => Promise<LaunchProfileView | null>
    list: () => Promise<LaunchProfileView[]>
    forget: (modelPath: string) => Promise<null>
    /** The public list as GitHub has it. `readList` takes what this version knows from it. */
    shared: () => Promise<unknown>
    confirm: () => Promise<number | null>
  }
  app: {
    about: () => Promise<AboutView>
  }
  update: {
    state: () => Promise<UpdateState>
    check: () => Promise<UpdateState>
    setEnabled: (on: boolean) => Promise<UpdateState>
    onChanged: (cb: (state: UpdateState) => void) => Unsubscribe
  }
  slots: {
    prepare: (conversationId: string) => Promise<{ slot: number; restored: number | null } | null>
    leave: (conversationId: string, tokens: number) => Promise<boolean>
    report: (conversationId: string, cacheTokens: number) => Promise<null>
  }
  data: {
    usage: () => Promise<DataUsage>
    deleteRuns: () => Promise<DataUsage>
    deleteConversations: () => Promise<DataUsage>
    /** Restarts the app, which deletes everything before it opens anything. */
    deleteAll: () => Promise<null>
    /** Set when this start deleted all app data: what is still there, and why. */
    erased: () => Promise<{ left: string[] } | null>
    setRetention: (days: number | null) => Promise<DataUsage>
  }
  coding: {
    pickProject: () => Promise<string | null>
    pickReadRoot: () => Promise<string | null>
    start: (req: CodingStartRequest) => Promise<CodingRunSummary>
    cancel: (runId: string) => Promise<null>
    /** Compact a run before the model's next step. Refused when the run is over. */
    compact: (runId: string) => Promise<null>
    /** Answer the question a run is waiting on. Refused when it no longer waits for that one. */
    decide: (runId: string, approval: number, allow: boolean) => Promise<null>
    list: () => Promise<{ runs: CodingRunSummary[]; lastProject: string | null }>
    get: (runId: string) => Promise<JournalEvent[]>
    changes: (runId: string) => Promise<ChangeSet | null>
    apply: (runId: string, options?: ApplyOptions) => Promise<ApplyResult>
    git: (runId: string) => Promise<GitState | null>
    undo: (runId: string) => Promise<ApplyResult>
    discard: (runId: string) => Promise<null>
    remove: (runId: string) => Promise<null>
    /** `servers` is whether MCP servers can run in it too. */
    sandbox: () => Promise<{ ok: boolean; reason: string | null; toolchain: string; servers: boolean }>
    capability: (model?: string | null) => Promise<CapabilityStatus>
    capabilityOf: (modelPath: string) => Promise<CapabilityStatus>
    evidence: (runId: string) => Promise<Evidence | null>
    checkBaseline: (runId: string) => Promise<Evidence | null>
    measure: (model?: string | null) => Promise<MeasureProgress>
    cancelMeasure: () => Promise<null>
    measureState: () => Promise<MeasureProgress | null>
    onMeasure: (cb: (progress: MeasureProgress) => void) => Unsubscribe
    onEvent: (cb: (event: JournalEvent) => void) => Unsubscribe
    onRunsChanged: (cb: (runs: CodingRunSummary[]) => void) => Unsubscribe
  }
  reader: {
    /** Open a link in the browser, or get back why it was held instead. */
    open: (url: string) => Promise<HeldLink | null>
    openExternal: (url: string) => Promise<null>
  }
  mcp: {
    list: () => Promise<McpSnapshot>
    save: (servers: McpServerConfig[]) => Promise<McpSnapshot>
    /** The version a server in the sandbox could be updated to, or null when it has the newest. */
    checkUpdate: (id: string) => Promise<string | null>
    /** Download that version, put it in the server's command and restart it. It is left as it was if that fails. */
    update: (id: string, version: string) => Promise<McpSnapshot>
    onChanged: (cb: (snap: McpSnapshot) => void) => Unsubscribe
  }
  search: {
    getBackend: () => Promise<string>
    setBackend: (url: string) => Promise<string>
  }
  tools: {
    list: () => Promise<ToolDefinition[]>
    run: (name: string, args: Record<string, unknown>, confirmed?: boolean) => Promise<ToolResult>
  }
  chat: {
    list: () => Promise<ConversationSummaryView[]>
    get: (id: string) => Promise<ConversationView | null>
    create: (systemPrompt?: string, tools?: string[]) => Promise<ConversationView>
    save: (conversation: ConversationView) => Promise<ConversationView>
    remove: (id: string) => Promise<null>
    search: (query: string) => Promise<ConversationSearchHitView[]>
    export: (id: string, format: 'md' | 'json') => Promise<string | null>
    /** Put a yes/no question about a message to the loaded model: how likely yes is, 0 to 1. */
    ask: (request: { url: string; apiKey: string | null; model: string | null; question: string; message: string }) => Promise<number>
    /** Ask where to put a text file, and write it there. Null when the person cancels. */
    saveFile: (name: string, content: string) => Promise<string | null>
    /** The same for a PDF, printed from sanitised HTML. */
    savePdf: (name: string, html: string) => Promise<string | null>
  }
  localApi: {
    get: () => Promise<LocalApiSettings>
    set: (api: LocalApiSettings) => Promise<LocalApiSettings>
    lanAddresses: () => Promise<string[]>
  }
  presets: {
    list: () => Promise<PromptPreset[]>
    save: (presets: PromptPreset[]) => Promise<PromptPreset[]>
  }
  settings: {
    theme: () => Promise<ThemeChoice>
    setTheme: (theme: ThemeChoice) => Promise<ThemeChoice>
    memory: () => Promise<MemoryNotes>
    setMemory: (notes: MemoryNotes) => Promise<MemoryNotes>
    startLast: () => Promise<boolean>
    setStartLast: (on: boolean) => Promise<boolean>
    effort: () => Promise<Effort>
    setEffort: (effort: Effort) => Promise<Effort>
  }
  network: {
    get: () => Promise<NetworkView>
    setOffline: (offline: boolean) => Promise<NetworkView>
    onChanged: (cb: (view: NetworkView) => void) => Unsubscribe
  }
  dialog: {
    pickModelFile: () => Promise<string | null>
    pickModelDir: () => Promise<string | null>
  }
}

/**
 * Turn a wire envelope into the value the page sees.
 * `{ ok: false, error }` becomes `throw new Error(error)`, matching the Electron preload.
 */
export function unwrapBridge<T>(res: IpcResponse<T>): T {
  if (res.ok) return res.value
  throw new Error(res.error)
}

/**
 * Tauri command for a page method.
 *
 * `server.startRouter` is `server_start_router`. `localApi.lanAddresses` is
 * `local_api_lan_addresses`. One rule, so the Rust name can be read off the call.
 */
export function bridgeCommand(group: string, method: string): string {
  return `${camelToSnake(group)}_${camelToSnake(method)}`
}

/**
 * Tauri event for a subscription.
 *
 * `server.onStatus` is `server:status`. `models.onMeasureSpeculationProgress`
 * is `models:measure-speculation-progress`. `localApi.onChanged` would
 * be `local-api:changed`. Names stay inside the set `listen` accepts.
 */
export function bridgeEvent(group: string, method: string): string {
  const body = /^on[A-Z]/.test(method) ? method.slice(2) : method
  return `${camelToSnake(group).replaceAll('_', '-')}:${camelToSnake(body).replaceAll('_', '-')}`
}

function camelToSnake(name: string): string {
  return name
    .replace(/([A-Z]+)([A-Z][a-z])/g, '$1_$2')
    .replace(/([a-z0-9])([A-Z])/g, '$1_$2')
    .toLowerCase()
}
