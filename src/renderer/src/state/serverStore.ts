import { create } from 'zustand'
import type {
  BinaryInfo,
  BinarySelection,
  FitSuggestion,
  IncludedLlama,
  ManagedBuild,
  GpuDevice,
  HealthCheckResult,
  LaunchProfileView,
  LaunchConfig,
  LogLine,
  ModelEntryView,
  RouterLaunch,
  RouterPlanView,
  ServedModel,
  ServerStatus,
  SpeculationMeasure,
  VramPlanView
} from '@shared/types.js'
import { DEFAULT_LAUNCH_CONFIG } from '@shared/types.js'
import { launchFromShared, type SharedProfile } from '@shared/sharedProfile.js'
import { embeddingLaunch } from '@shared/embed.js'
import { addLogLines } from '@shared/serverLog.js'
import { servedModel } from '@shared/served.js'
import { chooseNextQuant, nextQuantUp, repoOf, type QuantStep } from '@shared/nextQuant.js'

/** Bumps when the selected model changes, so that a slow answer about one cannot land on the next. */
let selectSeq = 0

const MAX_RENDERED_LOGS = 2000

let measuring: Promise<number | null> | null = null

/**
 * How fast the running model answers, in tokens a second. Whoever asks while it
 * is being measured gets the same answer: two replies at once slow each other.
 */
export function measureSpeed(): Promise<number | null> {
  measuring ??= window.llama.profiles
    .confirm()
    .catch(() => null)
    .finally(() => {
      measuring = null
    })
  return measuring
}

interface ServerState {
  status: ServerStatus | null
  binary: BinaryInfo | null
  binaries: BinaryInfo[]
  /** The official build, when one has been downloaded and probed. */
  managed: ManagedBuild | null
  /** The llama.cpp that comes with the app, in the Microsoft Store version. */
  bundled: IncludedLlama | null
  devices: GpuDevice[]
  models: ModelEntryView[]
  modelsLoading: boolean
  plan: VramPlanView | null
  fit: FitSuggestion | null
  fitLoading: boolean
  health: HealthCheckResult | null
  healthRunning: boolean
  /** Remembered settings for the selected model, if it has been launched before. */
  profile: LaunchProfileView | null
  /** True while the draft still matches the profile that was applied. */
  profileApplied: boolean
  /** The shared profile the draft was taken from. */
  shared: SharedProfile | null
  /** True while the draft is still what that profile says. */
  sharedApplied: boolean
  /** Speed the shared profile published, and what a short run on this machine got. */
  sharedCheck: { said: number; got: number } | null
  logs: LogLine[]
  lastSeq: number
  draft: LaunchConfig
  /** One model, or several behind a router. */
  launchMode: 'single' | 'router'
  /**
   * The router's models, by file, how many may be resident at once, and which
   * of those files are served for embeddings, on the CPU. The embedding
   * choice is not saved onto the model's launch profile.
   */
  routerDraft: { models: string[]; modelsMax: number; embed: string[] }
  routerPlan: RouterPlanView | null
  /** In router mode, the model chat and coding send their requests to; null picks a loaded one. */
  activeModel: string | null
  /** Why the projector was put where it was, when the app chose. */
  projectorChoice: string | null
  /** Speculative decoding measured with and without, for the draft being edited. */
  speculation: { running: boolean; step: string | null; result: SpeculationMeasure | null; error: string | null }
  /** A higher quant of the model that is running, when the VRAM it left free would hold it. */
  nextQuant: NextQuantOffer | null
  busy: boolean
  error: string | null

  init: () => Promise<void>
  selectBinary: (path: string) => Promise<void>
  adoptBinaries: (selection: BinarySelection) => void
  /** Read again which llama.cpp is used, and the devices it has. */
  refreshBinary: () => Promise<void>
  loadModels: (force?: boolean) => Promise<void>
  /** Delete one library file and refresh the list. Returns the bytes freed. */
  removeModel: (path: string) => Promise<number>
  addModelDir: () => Promise<void>
  refreshPlan: () => Promise<void>
  refreshFit: () => Promise<void>
  runHealthCheck: () => Promise<void>
  selectModel: (modelPath: string) => Promise<void>
  forgetProfile: () => Promise<void>
  /** Puts what a shared profile says in the draft, for the model that is chosen. */
  takeShared: (profile: SharedProfile) => void
  pullLogs: () => Promise<void>
  setDraft: (patch: Partial<LaunchConfig>) => void
  start: () => Promise<void>
  /** Starts this model in place of the one that is running, with the settings known for it. */
  runModel: (path: string) => Promise<void>
  /** As the app opens: starts the model that was used last, if that is wanted. */
  startLast: () => Promise<void>
  setLaunchMode: (mode: 'single' | 'router') => void
  toggleRouterModel: (path: string) => void
  toggleEmbed: (path: string) => void
  setRouterMax: (n: number) => void
  refreshRouterPlan: () => Promise<void>
  setActiveModel: (id: string | null) => void
  measureSpeculation: () => Promise<void>
  stop: () => Promise<void>
  refreshDevices: () => Promise<void>
  clearError: () => void
  dismissNextQuant: () => void
}

export interface NextQuantOffer extends QuantStep {
  /** The model that is running, which this is one step up from. */
  forPath: string
  freeMiB: number
  /** Where to download it from; null when it is already on disk. */
  repo: string | null
}

export const useServerStore = create<ServerState>((set, get) => ({
  status: null,
  binary: null,
  binaries: [],
  managed: null,
  bundled: null,
  devices: [],
  models: [],
  modelsLoading: false,
  plan: null,
  fit: null,
  fitLoading: false,
  health: null,
  healthRunning: false,
  profile: null,
  profileApplied: false,
  shared: null,
  sharedApplied: false,
  sharedCheck: null,
  logs: [],
  lastSeq: 0,
  draft: { modelPath: '', ...DEFAULT_LAUNCH_CONFIG },
  launchMode: 'single',
  routerDraft: { models: [], modelsMax: 1, embed: [] },
  routerPlan: null,
  activeModel: null,
  speculation: { running: false, step: null, result: null, error: null },
  projectorChoice: null,
  nextQuant: null,
  busy: false,
  error: null,

  async init() {
    const [status, binary, binaries, managed, bundled] = await Promise.all([
      window.llama.server.status(),
      window.llama.binary.info(),
      window.llama.binary.list(),
      window.llama.official.managed(),
      window.llama.official.bundled()
    ])
    set({ status, binary, binaries, managed, bundled, devices: binary.devices })
    // An adopted router is shown as the router it is.
    if (status.router) {
      set({
        launchMode: 'router',
        routerDraft: {
          models: status.router.models.map((m) => m.modelPath),
          modelsMax: status.router.modelsMax,
          embed: status.router.models.filter((m) => m.embed).map((m) => m.modelPath)
        }
      })
    }
    // Adopting a running server means its config is the truth, not our defaults.
    if (status.config) {
      set({ draft: status.config })
      try {
        const profile = await window.llama.profiles.get(status.config.modelPath)
        set({ profile, profileApplied: Boolean(profile) })
      } catch {
        // No profile yet is normal.
      }
    }
    await Promise.all([get().pullLogs(), get().loadModels()])
    void get().refreshFit()
  },

  async loadModels(force = false) {
    set({ modelsLoading: true })
    try {
      const models = force ? await window.llama.models.rescan() : await window.llama.models.list()
      set({ models })
      // A model may already be selected (adopted server, restored draft), so the
      // plan is refreshed as soon as the library is known.
      if (get().draft.modelPath) await get().refreshPlan()
    } catch (err) {
      set({ error: (err as Error).message })
    } finally {
      set({ modelsLoading: false })
    }
  },

  async removeModel(path) {
    const { freedBytes } = await window.llama.models.remove(path)
    const wasSelected = get().draft.modelPath === path
    await get().loadModels(true)
    if (wasSelected) {
      set((s) => ({
        draft: { ...s.draft, modelPath: '' },
        plan: null,
        fit: null,
        profile: null,
        profileApplied: false
      }))
    }
    return freedBytes
  },

  async addModelDir() {
    try {
      const dir = await window.llama.dialog.pickModelDir()
      if (dir) await get().loadModels(true)
    } catch (err) {
      set({ error: (err as Error).message })
    }
  },

  /**
   * llama.cpp's own fitting tool loads the model to measure, so this is only
   * called when the model or binary changes — never on a slider movement.
   */
  async refreshFit() {
    const { draft } = get()
    if (!draft.modelPath) {
      set({ fit: null })
      return
    }
    set({ fitLoading: true })
    try {
      set({ fit: await window.llama.models.fit(draft.modelPath) })
    } catch {
      set({ fit: null })
    } finally {
      set({ fitLoading: false })
    }
  },

  async runHealthCheck() {
    const { draft } = get()
    if (!draft.modelPath) {
      set({ error: 'Choose a model first — verifying needs one to load.' })
      return
    }
    set({ healthRunning: true, health: null, error: null })
    try {
      set({ health: await window.llama.binary.healthCheck(draft.modelPath, draft.gpuLayers) })
    } catch (err) {
      set({ error: (err as Error).message })
    } finally {
      set({ healthRunning: false })
    }
  },

  async refreshPlan() {
    const { draft } = get()
    if (!draft.modelPath) {
      set({ plan: null })
      return
    }
    try {
      set({
        plan: await window.llama.models.plan({
          modelPath: draft.modelPath,
          gpuLayers: draft.gpuLayers,
          contextSize: draft.contextSize || 4096,
          cacheTypeK: draft.cacheTypeK,
          cacheTypeV: draft.cacheTypeV,
          parallel: draft.parallel,
          cpuMoeLayers: draft.cpuMoeLayers,
          speculative: draft.speculative ?? 'auto',
          draftModelPath: draft.draftModelPath ?? null,
          mmprojPath: draft.mmprojPath,
          mmprojOffload: draft.mmprojOffload ?? true,
          autoFit: draft.autoFit
        })
      })
    } catch {
      // A file outside the scanned library cannot be planned for; the UI just
      // hides the estimate rather than showing an error for it.
      set({ plan: null })
    }
  },

  async pullLogs() {
    const fresh = await window.llama.logs.since(get().lastSeq)
    if (fresh.length === 0) return
    set((s) => addLogLines(s.logs, s.lastSeq, fresh, MAX_RENDERED_LOGS))
  },

  async selectBinary(path) {
    set({ busy: true, error: null })
    try {
      const binary = await window.llama.binary.select(path)
      // A different binary means a different allocator and a different verdict.
      set({ binary, devices: binary.devices, health: null, fit: null })
      void get().refreshPlan()
      void get().refreshFit()
    } catch (err) {
      set({ error: (err as Error).message })
    } finally {
      set({ busy: false })
    }
  },

  async refreshBinary() {
    const binary = await window.llama.binary.info()
    set({ binary, devices: binary.devices, health: null, fit: null })
    void get().refreshPlan()
    void get().refreshFit()
  },

  adoptBinaries(selection) {
    set({
      binary: selection.binary,
      binaries: selection.binaries,
      devices: selection.binary.devices,
      health: null,
      fit: null,
      error: null
    })
    void window.llama.official.managed().then((managed) => set({ managed }))
    void get().refreshPlan()
    void get().refreshFit()
  },

  /**
   * Choosing a model applies whatever settings last worked for it. Without this
   * you rediscover the same context and offload limits every time you come back
   * to a model, which is the pain this app exists to remove. One that has not
   * worked yet starts from the defaults, not from what the model before it had.
   */
  async selectModel(modelPath) {
    const previous = get().draft.modelPath
    if (modelPath === previous) return
    const seq = ++selectSeq
    // A vision model without its projector loads as text-only and never says
    // so, so the pairing found on disk is applied unless a profile overrides it.
    const projector = get().models.find((m) => m.path === modelPath)?.projectorPath ?? null
    set({
      health: null,
      fit: null,
      profile: null,
      profileApplied: false,
      shared: null,
      sharedApplied: false,
      sharedCheck: null,
      projectorChoice: null,
      draft: { ...DEFAULT_LAUNCH_CONFIG, modelPath, mmprojPath: projector }
    })
    void get().refreshPlan()

    let profile: LaunchProfileView | null = null
    try {
      profile = await window.llama.profiles.get(modelPath)
    } catch {
      // A missing profile is the normal case for a new model.
    }
    if (seq !== selectSeq) return

    if (profile) {
      set((s) => ({
        draft: { ...s.draft, ...profile.config, modelPath, speculative: profile.config.speculative ?? 'auto' },
        profile,
        profileApplied: true
      }))
      void get().refreshPlan()
      void get().refreshFit()
      return
    }

    // Where the projector goes, when no profile says: on the GPU only if the
    // model still has room there for the context coding runs need (#147).
    const placement = projector ? await projectorPlacement(modelPath, projector, get().draft) : null
    // A shared profile picked while that was worked out says it itself.
    if (seq !== selectSeq || get().shared) return
    set((s) => ({
      draft: { ...s.draft, modelPath, mmprojPath: projector, mmprojOffload: placement?.onGpu ?? true, speculative: 'auto' },
      projectorChoice: placement?.why ?? null
    }))
    void get().refreshPlan()
    void get().refreshFit()
  },

  async forgetProfile() {
    const modelPath = get().draft.modelPath
    if (!modelPath) return
    try {
      await window.llama.profiles.forget(modelPath)
    } catch (err) {
      set({ error: (err as Error).message })
      return
    }
    if (get().draft.modelPath !== modelPath) return
    set({ profile: null, profileApplied: false, shared: null, sharedApplied: false, sharedCheck: null })
  },

  takeShared(shared) {
    const { modelPath } = get().draft
    const projector = get().models.find((m) => m.path === modelPath)?.projectorPath ?? null
    set({ draft: launchFromShared(shared, modelPath, projector), shared, sharedApplied: true, profileApplied: false, projectorChoice: null })
    void get().refreshPlan()
    void get().refreshFit()
  },

  setDraft(patch) {
    const prevModel = get().draft.modelPath
    // Editing any launch setting means the draft is no longer the remembered
    // configuration, and the badge should stop claiming otherwise.
    if (Object.keys(patch).some((k) => k !== 'modelPath')) set({ profileApplied: false, sharedApplied: false })
    // A placement chosen by hand is not the app's choice any more.
    if ('mmprojOffload' in patch || 'mmprojPath' in patch) set({ projectorChoice: null })
    set((s) => ({ draft: { ...s.draft, ...patch } }))
    // Every knob changes the VRAM estimate, so it is recomputed continuously.
    void get().refreshPlan()
    // The fit suggestion and health result belong to a model, so they are
    // invalidated when it changes rather than shown against the wrong one.
    if (patch.modelPath && patch.modelPath !== prevModel) {
      set({ health: null })
      void get().refreshFit()
    }
  },

  async start() {
    const { draft, launchMode } = get()
    if (launchMode === 'router') {
      if (get().routerDraft.models.length === 0) {
        set({ error: 'Choose at least one model for the router.' })
        return
      }
      set({ busy: true, error: null })
      try {
        set({ status: await window.llama.server.startRouter(await routerLaunch(get())) })
      } catch (err) {
        set({ error: (err as Error).message })
      } finally {
        set({ busy: false })
      }
      return
    }
    if (!draft.modelPath) {
      set({ error: 'Choose a .gguf model first.' })
      return
    }
    set({ busy: true, error: null })
    try {
      const status = await window.llama.server.start(draft)
      set({ status })
    } catch (err) {
      set({ error: (err as Error).message })
    } finally {
      set({ busy: false })
    }
  },

  async runModel(path) {
    // One at a time: a second pick would stop what the first is starting.
    if (get().busy) return
    set({ error: null })
    if (get().status?.pid) {
      await get().stop()
      if (get().error) return
    }
    // Working out its settings can take a moment. Until then it is already on its way.
    set({ busy: true, launchMode: 'single' })
    try {
      await get().selectModel(path)
    } catch (err) {
      set({ busy: false, error: (err as Error).message })
      return
    }
    // The page of another model was opened meanwhile. What is chosen now is not what was asked for.
    if (get().draft.modelPath !== path) return set({ busy: false })
    await get().start()
  },

  async startLast() {
    const last = chatModels(get().models).find((m) => m.lastUsedAt)
    if (!last || !get().binary?.path || !(await window.llama.server.lastDue())) return
    // A model that runs, or that someone has chosen by now, is not replaced.
    const { status, busy, draft } = get()
    if (!status?.pid && !busy && !draft.modelPath) await get().runModel(last.path)
  },

  setLaunchMode(launchMode) {
    set({ launchMode })
    if (launchMode === 'router') void get().refreshRouterPlan()
  },

  toggleRouterModel(path) {
    const { routerDraft } = get()
    const models = routerDraft.models.includes(path) ? routerDraft.models.filter((p) => p !== path) : [...routerDraft.models, path]
    const embed = routerDraft.embed.filter((p) => models.includes(p))
    set({ routerDraft: { models, embed, modelsMax: Math.min(routerDraft.modelsMax, Math.max(1, models.length)) } })
    void get().refreshRouterPlan()
  },

  toggleEmbed(path) {
    const { routerDraft } = get()
    if (!routerDraft.models.includes(path)) return
    const embed = routerDraft.embed.includes(path) ? routerDraft.embed.filter((p) => p !== path) : [...routerDraft.embed, path]
    set({ routerDraft: { ...routerDraft, embed } })
    void get().refreshRouterPlan()
  },

  setRouterMax(n) {
    const { routerDraft } = get()
    set({ routerDraft: { ...routerDraft, modelsMax: Math.max(1, Math.min(n, Math.max(1, routerDraft.models.length))) } })
    void get().refreshRouterPlan()
  },

  async refreshRouterPlan() {
    if (get().routerDraft.models.length === 0) {
      set({ routerPlan: null })
      return
    }
    try {
      set({ routerPlan: await window.llama.models.planRouter(await routerLaunch(get())) })
    } catch {
      set({ routerPlan: null })
    }
  },

  setActiveModel(activeModel) {
    set({ activeModel })
  },

  async measureSpeculation() {
    const { draft } = get()
    set({ speculation: { running: true, step: 'starting', result: null, error: null } })
    const off = window.llama.models.onMeasureSpeculationProgress((step) => set({ speculation: { ...get().speculation, step } }))
    try {
      const result = await window.llama.models.measureSpeculation(draft)
      set({ speculation: { running: false, step: null, result, error: null } })
    } catch (err) {
      set({ speculation: { running: false, step: null, result: null, error: (err as Error).message } })
    } finally {
      off()
    }
  },

  async stop() {
    set({ busy: true, error: null })
    try {
      set({ status: await window.llama.server.stop() })
    } catch (err) {
      set({ error: (err as Error).message })
    } finally {
      set({ busy: false })
    }
  },

  async refreshDevices() {
    try {
      set({ devices: await window.llama.binary.devices() })
    } catch (err) {
      set({ error: (err as Error).message })
    }
  },

  clearError() {
    set({ error: null })
  },

  dismissNextQuant() {
    const offer = get().nextQuant
    if (offer) dismissedSteps.add(`${offer.forPath}\n${offer.path}`)
    set({ nextQuant: null })
  }
}))

/** The models to choose from for Chat and Work, the last used first. */
export function chatModels(models: ModelEntryView[]): ModelEntryView[] {
  return models
    .filter((model) => !model.isProjector && !model.error && model.hasChatTemplate)
    .sort((a, b) => (b.lastUsedAt ?? 0) - (a.lastUsedAt ?? 0) || b.mtimeMs - a.mtimeMs)
}

/** Offers turned down this session, as `running\noffered`. */
const dismissedSteps = new Set<string>()

/**
 * The next quant up for a launch that just became ready: one on disk first,
 * else one in the repo it was downloaded from. A launch with experts in
 * system RAM, or with layers left on the CPU, has no VRAM to spare.
 */
async function findNextQuant(config: LaunchConfig): Promise<NextQuantOffer | null> {
  const store = useServerStore
  const { models } = store.getState()
  const current = models.find((m) => m.path === config.modelPath)
  if (!current || config.cpuMoeLayers !== 0) return null
  if (!config.autoFit && current.blockCount != null && config.gpuLayers >= 0 && config.gpuLayers <= current.blockCount) return null
  await store.getState().refreshDevices()
  const freeMiB = store.getState().devices[0]?.freeMiB
  if (freeMiB == null) return null
  const mine = { path: current.path, size: current.fileSize }
  const local = nextQuantUp(mine, models.map((m) => ({ path: m.path, size: m.fileSize, isProjector: m.isProjector })), freeMiB)
  let repo: string | null = null
  try {
    const offer = await chooseNextQuant(
      local,
      (step) => dismissedSteps.has(`${current.path}\n${step.path}`),
      async () => {
        repo = repoOf(current.path, await window.llama.downloads.list())
        if (!repo) return null
        const onDisk = new Set(models.map((m) => m.fileName.toLowerCase()))
        const files = (await window.llama.downloads.files(repo)).filter((f) => !onDisk.has((f.path.split('/').pop() ?? f.path).toLowerCase()))
        return nextQuantUp(mine, files, freeMiB)
      }
    )
    return offer && { ...offer.step, forPath: current.path, freeMiB, repo: offer.fromRepo ? repo : null }
  } catch {
    // Offline, or the repo is gone: there is nothing to offer, which is not an error.
    return null
  }
}

/**
 * Each of the router's models with the launch it last worked with — its
 * profile — or the defaults with its projector, as choosing it on its own
 * would give.
 */
async function routerLaunch(s: ServerState): Promise<RouterLaunch> {
  const models = await Promise.all(
    s.routerDraft.models.map(async (modelPath): Promise<LaunchConfig> => {
      let profile: LaunchProfileView | null = null
      try {
        profile = await window.llama.profiles.get(modelPath)
      } catch {
        // None yet: the defaults.
      }
      const projector = s.models.find((m) => m.path === modelPath)?.projectorPath ?? null
      const base = profile
        ? { ...DEFAULT_LAUNCH_CONFIG, ...profile.config, modelPath }
        : { ...DEFAULT_LAUNCH_CONFIG, modelPath, mmprojPath: projector }
      // Overlaid here, not saved onto the profile. A later one-model launch
      // of this file has to chat, and an embedding launch cannot.
      return embeddingLaunch(base, s.routerDraft.embed.includes(modelPath))
    })
  )
  return { models, modelsMax: s.routerDraft.modelsMax }
}

/** The context a coding run needs, from the capability record's measurements. */
const CODING_CONTEXT = 16384
/** The free memory llama.cpp's own --fit keeps in hand, which a launch here should leave too. */
const FIT_MARGIN_MIB = 1024

/**
 * Whether a vision projector should go on the GPU: only when the model, a
 * coding run's context and the projector all fit with --fit's margin left.
 * On an 8 GB card the 9B's 1.1 GiB projector does not, and on the GPU it
 * cost the model three quarters of its context and a fifth of its speed;
 * on the CPU an image takes about two seconds longer.
 */
async function projectorPlacement(modelPath: string, projector: string, draft: LaunchConfig): Promise<{ onGpu: boolean; why: string } | null> {
  try {
    const plan = await window.llama.models.plan({
      modelPath,
      gpuLayers: 999,
      contextSize: CODING_CONTEXT,
      cacheTypeK: draft.cacheTypeK,
      cacheTypeV: draft.cacheTypeV,
      parallel: 1,
      cpuMoeLayers: draft.cpuMoeLayers,
      mmprojPath: projector,
      mmprojOffload: true
    })
    if (plan.freeMiB === null) return null
    const gib = (mib: number): string => `${(mib / 1024).toFixed(1)} GiB`
    return plan.totalMiB + FIT_MARGIN_MIB <= plan.freeMiB
      ? { onGpu: true, why: `On the GPU: with it, this model and a ${CODING_CONTEXT.toLocaleString()}-token context take ${gib(plan.totalMiB)} of ${gib(plan.freeMiB)} free.` }
      : {
          onGpu: false,
          why: `On the CPU: on the GPU it would take ${gib(plan.projectorMiB)}, and this model with a ${CODING_CONTEXT.toLocaleString()}-token context would not fit beside it in ${gib(plan.freeMiB)} free.`
        }
  } catch {
    return null
  }
}

/** The model requests go to now: the one picked, in a router, or the only one. */
export function currentServed(): ServedModel | null {
  const { status, activeModel } = useServerStore.getState()
  return servedModel(status, activeModel)
}

/** Wire the push events from main into the store. Called once at mount. */
export function subscribeToMain(): () => void {
  const store = useServerStore
  let wasReady = false
  const offStatus = window.llama.server.onStatus((status) => {
    store.setState({ status })
    // Main records a profile once a launch actually reaches ready, so the badge
    // only becomes accurate after that write has happened.
    const active = store.getState().activeModel
    if (active && status.router?.models.some((m) => m.embed && m.id === active)) {
      store.setState({ activeModel: null })
    }
    const nowReady = status.phase === 'ready'
    const modelPath = status.config?.modelPath
    if (nowReady && !wasReady && modelPath && !status.router && status.config && !status.adopted) {
      const config = status.config
      store.setState({ nextQuant: null })
      void findNextQuant(config).then((nextQuant) => {
        const now = store.getState().status
        if (nextQuant && now?.phase === 'ready' && now.config?.modelPath === config.modelPath) store.setState({ nextQuant })
      })
    }
    if (nowReady && !wasReady && modelPath && !status.router) {
      const snap = store.getState()
      // Only a launch as a shared profile has it is compared with what that says.
      const said = !status.adopted && snap.sharedApplied && snap.shared ? snap.shared.speed : null
      void (async () => {
        const got = said != null ? await measureSpeed() : null
        try {
          // The profile is written after /props returns, so give that write a moment.
          let profile = await window.llama.profiles.get(modelPath)
          if (!profile) {
            await new Promise((resolve) => setTimeout(resolve, 400))
            if (store.getState().draft.modelPath !== modelPath) return
            profile = await window.llama.profiles.get(modelPath)
          }
          if (store.getState().draft.modelPath !== modelPath) return
          store.setState({
            profile,
            profileApplied: Boolean(profile),
            // The list on the Models tab says when each was last launched.
            models: store.getState().models.map((m) => (profile && m.path === modelPath ? { ...m, lastUsedAt: profile.lastUsedAt } : m)),
            sharedApplied: false,
            shared: profile ? null : store.getState().shared,
            sharedCheck: said != null && got != null ? { said, got } : null
          })
        } catch {
          // The badge stays as it was until the next launch.
        }
      })()
    }
    wasReady = nowReady
  })
  const offLogs = window.llama.logs.onChanged(() => {
    void store.getState().pullLogs()
  })
  return () => {
    offStatus()
    offLogs()
  }
}
