import { contextBridge, ipcRenderer } from 'electron'
import { unwrapBridge, type LlamaGuiApi } from '@shared/llamaApi.js'
import { IPC } from '@shared/ipc.js'
import type { ThemeChoice } from '@shared/theme.js'
import type { NetworkView } from '@shared/network.js'
import type { SharedProfileOffer } from '@shared/sharedProfile.js'
import type { ApplyOptions, ApplyResult, ChangeSet, CodingRunList, CodingRunSummary, CodingRunTicket, CodingStartRequest, GitState, JournalEvent } from '@shared/coding.js'
import type { CapabilityStatus, MeasureProgress } from '@shared/capability.js'
import type { Evidence } from '@shared/evidence.js'
import type {
  UpdateState,
  ConversationSearchHitView,
  PromptPreset,
  LocalApiSettings,
  BinaryInfo,
  BinarySelection,
  LlamaDownloadProgress,
  LlamaUpdateView,
  ManagedBuild,
  ConversationSummaryView,
  ConversationView,
  FitSuggestion,
  GpuDevice,
  GpuSensor,
  BenchRequest,
  BenchRunView,
  ContextMenuCommand,
  ContextMenuRequest,
  MachineProfileView,
  DownloadJob,
  HealthCheckResult,
  HfFile,
  HfModel,
  RemoteFit,
  LaunchProfileView,
  IpcResponse,
  LaunchConfig,
  LogLine,
  ModelEntryView,
  McpServerConfig,
  McpServerState,
  AboutView,
  McpSnapshot,
  ReaderState,
  ToolDefinition,
  ToolResult,
  ServerStatus,
  VramPlanView,
  RouterLaunch,
  SpeculationMeasure,
  DataUsage,
  ServedModel,
  RouterPlanView
} from '@shared/types.js'

/**
 * The entire privileged surface available to the renderer. Anything not listed
 * here is unreachable from the UI — no fs, no child_process, no ipcRenderer.
 */
async function invoke<T>(channel: string, ...args: unknown[]): Promise<T> {
  const res = (await ipcRenderer.invoke(channel, ...args)) as IpcResponse<T>
  return unwrapBridge(res)
}

/** Returns an unsubscribe function so React effects can clean up properly. */
function subscribe<T>(channel: string, cb: (payload: T) => void): () => void {
  const listener = (_e: unknown, payload: T): void => cb(payload)
  ipcRenderer.on(channel, listener)
  return () => {
    ipcRenderer.removeListener(channel, listener)
  }
}

/**
 * Identities for coding runs. They stay in this isolated preload: the page
 * names a run by id, and the request that leaves here also carries the
 * identity issued for it. A reload asks for them again with the run list.
 */
const runIdentities = new Map<string, string>()

function rememberRuns(identities: Record<string, string>): void {
  for (const [id, identity] of Object.entries(identities)) runIdentities.set(id, identity)
}

function runIdentity(runId: string): string {
  return runIdentities.get(runId) ?? ''
}

const api = {
  server: {
    status: () => invoke<ServerStatus>(IPC.serverStatus),
    start: (config: LaunchConfig) => invoke<ServerStatus>(IPC.serverStart, config),
    startRouter: (launch: RouterLaunch) => invoke<ServerStatus>(IPC.serverStartRouter, launch),
    ensureModel: (id: string | null) => invoke<ServedModel>(IPC.serverEnsureModel, id),
    stop: () => invoke<ServerStatus>(IPC.serverStop),
    onStatus: (cb: (status: ServerStatus) => void) => subscribe(IPC.serverStatusChanged, cb)
  },
  logs: {
    since: (afterSeq: number) => invoke<LogLine[]>(IPC.logsSince, afterSeq),
    onChanged: (cb: () => void) => subscribe<void>(IPC.logsChanged, cb)
  },
  binary: {
    info: () => invoke<BinaryInfo>(IPC.binaryInfo),
    /** Every llama.cpp install found, so the user can pick between them. */
    list: () => invoke<BinaryInfo[]>(IPC.binaryList),
    select: (path: string) => invoke<BinaryInfo>(IPC.binarySelect, path),
    /** Load a model and generate a token — the only check that catches a broken backend. */
    healthCheck: (modelPath: string, gpuLayers: number) =>
      invoke<HealthCheckResult>(IPC.binaryHealthCheck, { modelPath, gpuLayers }),
    devices: () => invoke<GpuDevice[]>(IPC.binaryDevices)
  },
  gpu: {
    /** Temperature, power and clock. Empty when this machine has nothing to read. */
    sensors: () => invoke<GpuSensor[]>(IPC.gpuSensors)
  },
  official: {
    /** The downloaded build, or null when there is none. */
    managed: () => invoke<ManagedBuild | null>(IPC.llamaManaged),
    /** Backend and channel only. The main process chooses the URL. */
    install: (choice: { backend: 'vulkan' | 'cpu'; channel: 'pinned' | 'newest' }) =>
      invoke<BinarySelection>(IPC.llamaInstall, choice),
    cancel: () => invoke<null>(IPC.llamaCancel),
    open: () => invoke<null>(IPC.llamaOpen),
    remove: () => invoke<BinarySelection>(IPC.llamaRemove),
    /** A file dialog in the main process, then the same probe as selecting a binary. */
    pick: () => invoke<BinarySelection | null>(IPC.binaryPick),
    onProgress: (cb: (progress: LlamaDownloadProgress) => void) => subscribe(IPC.llamaProgress, cb),
    /** Whether a newer pinned build is offered. The page does not send a tag. */
    update: () => invoke<LlamaUpdateView>(IPC.llamaUpdateView),
    /** `on` or `off` only. */
    setUpdate: (choice: 'on' | 'off') => invoke<LlamaUpdateView>(IPC.llamaUpdateSet, choice),
    /** Install the offered pinned build. No path, tag or URL. */
    installUpdate: () => invoke<BinarySelection>(IPC.llamaUpdateInstall),
    /** Go back to the previous managed build. No path, tag or URL. */
    restoreUpdate: () => invoke<BinarySelection>(IPC.llamaUpdateBack),
    onUpdate: (cb: (view: LlamaUpdateView) => void) => subscribe(IPC.llamaUpdateChanged, cb)
  },
  models: {
    list: () => invoke<ModelEntryView[]>(IPC.modelsList),
    rescan: () => invoke<ModelEntryView[]>(IPC.modelsRescan),
    /** Unlink one file from the library. The path has to be one the last scan returned. */
    remove: (path: string) => invoke<{ freedBytes: number }>(IPC.modelsDelete, path),
    fit: (modelPath: string) => invoke<FitSuggestion | null>(IPC.modelFit, modelPath),
    plan: (req: {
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
    }) => invoke<VramPlanView>(IPC.modelPlan, req),
    planRouter: (launch: RouterLaunch) => invoke<RouterPlanView>(IPC.modelPlanRouter, launch),
    measureSpeculation: (config: LaunchConfig) => invoke<SpeculationMeasure>(IPC.modelMeasureSpeculation, config),
    onMeasureSpeculationProgress: (cb: (step: string) => void) => subscribe<string>(IPC.modelMeasureSpeculationProgress, cb)
  },
  downloads: {
    search: (query: string, chatOnly = true) => invoke<HfModel[]>(IPC.hfSearch, { query, chatOnly }),
    files: (repo: string) => invoke<HfFile[]>(IPC.hfFiles, repo),
    /** Whether each quant in a repo will fit this machine's VRAM. */
    fit: (repo: string) => invoke<RemoteFit[]>(IPC.hfFit, repo),
    start: (repo: string, file: string, expectedBytes: number) =>
      invoke<DownloadJob>(IPC.downloadStart, { repo, file, expectedBytes }),
    cancel: (id: string) => invoke<null>(IPC.downloadCancel, id),
    /** Remove one finished entry from the list; the transfer is untouched. */
    forget: (id: string) => invoke<null>(IPC.downloadForget, id),
    clearFinished: () => invoke<null>(IPC.downloadClearFinished),
    list: () => invoke<DownloadJob[]>(IPC.downloadList),
    onChanged: (cb: (job: DownloadJob) => void) => subscribe(IPC.downloadChanged, cb)
  },
  contextMenu: {
    /** Right-click details from the main process, which owns the spell-checker. */
    onShow: (cb: (request: ContextMenuRequest) => void) =>
      subscribe<ContextMenuRequest>(IPC.contextMenuShow, cb),
    send: (command: ContextMenuCommand) => ipcRenderer.send(IPC.contextMenuCommand, command)
  },
  menu: {
    /** Menu items ask the renderer to do what the UI already does. */
    onAction: (cb: (action: string) => void) => subscribe<string>(IPC.menuAction, cb)
  },
  machine: {
    /** What has been measured about this machine, and what is still assumed. */
    profile: () => invoke<MachineProfileView>(IPC.machineProfile)
  },
  bench: {
    start: (request: BenchRequest) => invoke<BenchRunView>(IPC.benchStart, request),
    cancel: () => invoke<null>(IPC.benchCancel),
    state: () => invoke<BenchRunView | null>(IPC.benchState),
    onChanged: (cb: (run: BenchRunView) => void) => subscribe(IPC.benchChanged, cb)
  },
  profiles: {
    /** The known-good settings remembered for a model, if any. */
    get: (modelPath: string) => invoke<LaunchProfileView | null>(IPC.profileGet, modelPath),
    list: () => invoke<LaunchProfileView[]>(IPC.profileList),
    forget: (modelPath: string) => invoke<null>(IPC.profileForget, modelPath),
    /** A shared starting point when this machine has no measurement of its own. */
    shared: (modelPath: string) => invoke<SharedProfileOffer | null>(IPC.profileShared, modelPath),
    /** Open the measurement issue with this machine's numbers filled in. Nothing is sent here. */
    share: (modelPath: string, tokPerSec: number | null) => invoke<null>(IPC.profileShare, modelPath, tokPerSec),
    /** Tokens per second from a short completion on the server that is already running. */
    confirm: () => invoke<number | null>(IPC.profileConfirm)
  },
  app: {
    /** Name, version and the runtimes underneath, for the About panel. */
    about: () => invoke<AboutView>(IPC.appAbout)
  },
  update: {
    state: () => invoke<UpdateState>(IPC.updateState),
    check: () => invoke<UpdateState>(IPC.updateCheck),
    /** Quit, install the downloaded update, and start the new version. */
    restart: () => invoke<null>(IPC.updateRestart),
    setEnabled: (on: boolean) => invoke<UpdateState>(IPC.updateSetEnabled, on),
    onChanged: (cb: (state: UpdateState) => void) => subscribe<UpdateState>(IPC.updateChanged, cb)
  },
  slots: {
    prepare: (conversationId: string) => invoke<{ slot: number; restored: number | null } | null>(IPC.slotsPrepare, conversationId),
    leave: (conversationId: string, tokens: number) => invoke<boolean>(IPC.slotsLeave, conversationId, tokens),
    report: (conversationId: string, cacheTokens: number) => invoke<null>(IPC.slotsReport, conversationId, cacheTokens)
  },
  data: {
    usage: () => invoke<DataUsage>(IPC.dataUsage),
    deleteRuns: () => invoke<DataUsage>(IPC.dataDeleteRuns),
    deleteConversations: () => invoke<DataUsage>(IPC.dataDeleteConversations),
    deleteAll: () => invoke<null>(IPC.dataDeleteAll),
    setRetention: (days: number | null) => invoke<DataUsage>(IPC.dataSetRetention, days)
  },
  coding: {
    pickProject: () => invoke<string | null>(IPC.codingPickProject),
    pickReadRoot: () => invoke<string | null>(IPC.codingPickReadRoot),
    start: async (req: CodingStartRequest) => {
      const { run, identity } = await invoke<CodingRunTicket>(IPC.codingStart, req)
      rememberRuns({ [run.id]: identity })
      return run
    },
    cancel: (runId: string) => invoke<null>(IPC.codingCancel, runId, runIdentity(runId)),
    list: async () => {
      const { runs, lastProject, identities } = await invoke<CodingRunList>(IPC.codingList)
      rememberRuns(identities)
      return { runs, lastProject }
    },
    /** The journal so far, for reconnecting after a reload. */
    get: (runId: string) => invoke<JournalEvent[]>(IPC.codingGet, runId, runIdentity(runId)),
    /** An edit run's changes against its baseline; null for an inspect run. */
    changes: (runId: string) => invoke<ChangeSet | null>(IPC.codingChanges, runId, runIdentity(runId)),
    apply: (runId: string, options?: ApplyOptions) => invoke<ApplyResult>(IPC.codingApply, runId, runIdentity(runId), options ?? {}),
    git: (runId: string) => invoke<GitState | null>(IPC.codingGit, runId, runIdentity(runId)),
    undo: (runId: string) => invoke<ApplyResult>(IPC.codingUndo, runId, runIdentity(runId)),
    discard: (runId: string) => invoke<null>(IPC.codingDiscard, runId, runIdentity(runId)),
    /** Remove one run from the Coding list. The identity is dropped only after that succeeds. */
    remove: async (runId: string) => {
      const result = await invoke<null>(IPC.codingDelete, runId, runIdentity(runId))
      runIdentities.delete(runId)
      return result
    },
    /** Whether commands can be run on this machine, with the reason when not. */
    sandbox: () => invoke<{ ok: boolean; reason: string | null; toolchain: string }>(IPC.codingSandbox),
    capability: (model?: string | null) => invoke<CapabilityStatus>(IPC.codingCapability, model ?? null),
    capabilityOf: (modelPath: string) => invoke<CapabilityStatus>(IPC.codingCapabilityOf, modelPath),
    evidence: (runId: string) => invoke<Evidence | null>(IPC.codingEvidence, runId, runIdentity(runId)),
    checkBaseline: (runId: string) => invoke<Evidence | null>(IPC.codingCheckBaseline, runId, runIdentity(runId)),
    measure: (model?: string | null) => invoke<MeasureProgress>(IPC.codingMeasure, model ?? null),
    cancelMeasure: () => invoke<null>(IPC.codingMeasureCancel),
    measureState: () => invoke<MeasureProgress | null>(IPC.codingMeasureState),
    onMeasure: (cb: (progress: MeasureProgress) => void) => subscribe<MeasureProgress>(IPC.codingMeasureChanged, cb),
    onEvent: (cb: (event: JournalEvent) => void) => subscribe<JournalEvent>(IPC.codingEvent, cb),
    onRunsChanged: (cb: (runs: CodingRunSummary[]) => void) =>
      subscribe<CodingRunSummary[]>(IPC.codingRunsChanged, cb)
  },
  reader: {
    /** Open a page in the sandboxed pane. Never navigates this window. */
    open: (url: string) => invoke<ReaderState | null>(IPC.readerOpen, url),
    close: () => invoke<ReaderState | null>(IPC.readerClose),
    back: () => invoke<null>(IPC.readerBack),
    /** Where the pane should draw, or null while something covers it. */
    setBounds: (bounds: { x: number; y: number; width: number; height: number } | null) =>
      invoke<null>(IPC.readerBounds, bounds),
    openExternal: (url: string) => invoke<null>(IPC.readerExternal, url),
    /** Open the held private page after all (true), or let it go (false). */
    decideHeld: (open: boolean) => invoke<ReaderState | null>(IPC.readerHeld, open),
    onChanged: (cb: (state: ReaderState) => void) => subscribe<ReaderState>(IPC.readerChanged, cb)
  },
  mcp: {
    list: () => invoke<McpSnapshot>(IPC.mcpList),
    save: (servers: McpServerConfig[]) => invoke<McpSnapshot>(IPC.mcpSave, servers),
    onChanged: (cb: (snap: McpSnapshot) => void) => subscribe<McpSnapshot>(IPC.mcpChanged, cb)
  },
  search: {
    /** A SearXNG instance to use instead of the default engine. */
    getBackend: () => invoke<string>(IPC.searchBackendGet),
    setBackend: (url: string) => invoke<string>(IPC.searchBackendSet, url)
  },
  tools: {
    list: () => invoke<ToolDefinition[]>(IPC.toolsList),
    run: (name: string, args: Record<string, unknown>, confirmed = false) =>
      invoke<ToolResult>(IPC.toolsRun, { name, args, confirmed })
  },
  chat: {
    list: () => invoke<ConversationSummaryView[]>(IPC.chatList),
    get: (id: string) => invoke<ConversationView | null>(IPC.chatGet, id),
    create: (systemPrompt?: string, tools?: string[]) =>
      invoke<ConversationView>(IPC.chatCreate, systemPrompt ?? '', tools ?? []),
    save: (conversation: ConversationView) => invoke<ConversationView>(IPC.chatSave, conversation),
    remove: (id: string) => invoke<null>(IPC.chatDelete, id),
    search: (query: string) => invoke<ConversationSearchHitView[]>(IPC.chatSearch, query),
    /** Asks where to save; the path written, or null if the dialog was cancelled. */
    export: (id: string, format: 'md' | 'json') => invoke<string | null>(IPC.chatExport, id, format)
  },
  localApi: {
    get: () => invoke<LocalApiSettings>(IPC.localApiGet),
    set: (api: LocalApiSettings) => invoke<LocalApiSettings>(IPC.localApiSet, api),
    lanAddresses: () => invoke<string[]>(IPC.lanAddresses)
  },
  presets: {
    list: () => invoke<PromptPreset[]>(IPC.presetsList),
    save: (presets: PromptPreset[]) => invoke<PromptPreset[]>(IPC.presetsSave, presets)
  },
  settings: {
    theme: () => invoke<ThemeChoice>(IPC.themeGet),
    setTheme: (theme: ThemeChoice) => invoke<ThemeChoice>(IPC.themeSet, theme)
  },
  network: {
    get: () => invoke<NetworkView>(IPC.networkGet),
    setOffline: (offline: boolean) => invoke<NetworkView>(IPC.networkSetOffline, offline),
    onChanged: (cb: (view: NetworkView) => void) => subscribe(IPC.networkChanged, cb)
  },
  dialog: {
    pickModelFile: () => invoke<string | null>(IPC.pickModelFile),
    pickModelDir: () => invoke<string | null>(IPC.pickModelDir)
  }
}

/** Checked against the shared contract. Electron's object is the one the page already calls. */
const llamaPreloadApi = api satisfies LlamaGuiApi

export type { LlamaGuiApi }
export { llamaPreloadApi }

contextBridge.exposeInMainWorld('llama', llamaPreloadApi)
