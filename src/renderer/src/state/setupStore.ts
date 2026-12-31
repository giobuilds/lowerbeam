import { create, type StoreApi } from 'zustand'
import type { DownloadJob, ModelEntryView, RunsOn, SetupView } from '@shared/types.js'
import { modelTitle, type SharedProfile } from '@shared/sharedProfile.js'
import { alreadyHere, canHold, starters, type Computer, type Offer } from '@shared/starterModels.js'
import { useDownloadStore } from './downloadStore.js'
import { useGraphicsStore } from './graphicsStore.js'
import { measureSpeed, useServerStore } from './serverStore.js'

export const STEPS = ['welcome', 'computer', 'model', 'test', 'ready'] as const
export type Step = (typeof STEPS)[number]

/** What the test page is doing. `compare` only happens where graphics are part of the processor. */
export type Stage = 'idle' | 'download' | 'compare' | 'start' | 'passed'

/** One to download, also as someone else runs it, or a file that is already on this computer. */
export type Choice = { kind: 'offer'; offer: Offer; shared?: SharedProfile } | { kind: 'mine'; model: ModelEntryView }

/** The model of a shared profile, as something to download. */
export const choiceOf = (shared: SharedProfile): Choice => ({
  kind: 'offer',
  offer: { name: modelTitle(shared.file), repo: shared.repo ?? '', file: shared.file, bytes: shared.bytes, imageBytes: 0, why: '' },
  shared
})

export const pickId = (pick: Choice): string => (pick.kind === 'mine' ? pick.model.path : pick.shared ? `shared ${JSON.stringify(pick.shared)}` : pick.offer.file)
export const pickName = (pick: Choice): string => (pick.kind === 'offer' ? pick.offer.name : pick.model.name || pick.model.fileName)

interface SetupState {
  /** Null until it is known whether it is due. */
  open: boolean | null
  view: SetupView | null
  step: Step
  pick: Choice | null
  stage: Stage
  /** The stage it stopped at, and why. */
  error: string | null
  /** Tokens a second, from the model as it was started. */
  speed: number | null
  /** Where it runs, if that was tested. */
  runsOn: RunsOn | null

  load: () => Promise<void>
  /** Opens it again, from Settings. */
  again: () => Promise<void>
  go: (step: Step) => void
  choose: (pick: Choice) => void
  /** Downloads the model if it is not here, finds out what runs it best, and starts it. */
  run: () => Promise<void>
  cancel: () => Promise<void>
  /** Leaves it, and does not open it by itself again. */
  leave: () => void
}

/** A cancelled run stops at its next step: every step looks whether it is still the latest. */
let latest = 0
class Stopped extends Error {}

export const useSetupStore = create<SetupState>((set, get) => ({
  open: null,
  view: null,
  step: 'welcome',
  pick: null,
  stage: 'idle',
  error: null,
  speed: null,
  runsOn: null,

  async load() {
    try {
      const view = await window.llama.setup.state()
      set({ view, open: view.due })
    } catch {
      // The app works without it.
      set({ open: false })
    }
  },

  async again() {
    const view = await window.llama.setup.state().catch(() => get().view)
    set({ view, open: true, step: 'welcome', pick: null, stage: 'idle', error: null, speed: null, runsOn: null })
  },

  go(step) {
    set({ step })
  },

  choose(pick) {
    const before = get().pick
    if (before && pickId(before) === pickId(pick)) return
    set({ pick, stage: 'idle', error: null, speed: null, runsOn: null })
  },

  async run() {
    const { pick } = get()
    if (!pick) return
    const mine = ++latest
    const go = (patch: Partial<SetupState>): void => {
      if (mine !== latest) throw new Stopped()
      set(patch)
    }
    try {
      go({ stage: 'download', error: null, speed: null, runsOn: null })
      const path = pick.kind === 'mine' ? pick.model.path : await fetched(pick.offer, () => mine === latest)
      go({ stage: 'start' })
      // The test and the start both need the memory the running one holds.
      if (useServerStore.getState().status?.pid) await useServerStore.getState().stop()
      await useServerStore.getState().loadModels(true)
      go({})
      await useServerStore.getState().selectModel(path)
      const runsOn = await compared(path, () => go({ stage: 'compare' }))
      // What worked on this computer before counts more than what worked on another.
      if (pick.kind === 'offer' && pick.shared && !useServerStore.getState().profile) useServerStore.getState().takeShared(pick.shared)
      go({ stage: 'start', runsOn })
      await started()
      const speed = await measureSpeed()
      go({ stage: 'passed', speed })
      void window.llama.setup.done().catch(() => {})
    } catch (err) {
      if (err instanceof Stopped || mine !== latest) return
      set({ error: (err as Error).message })
    }
  },

  async cancel() {
    const { stage, pick } = get()
    latest++
    set({ stage: 'idle', error: null })
    if (stage === 'download' && pick?.kind === 'offer') {
      const mine = useDownloadStore.getState().jobs.filter((job) => job.repo === pick.offer.repo && isGoing(job))
      // The one that waits goes first: the end of the other would start it.
      for (const job of mine.sort((a) => (a.state === 'queued' ? -1 : 1))) await useDownloadStore.getState().cancel(job.id)
    }
    if (stage === 'compare') await useGraphicsStore.getState().cancel()
    if (stage === 'start') await useServerStore.getState().stop()
  },

  leave() {
    latest++
    set({ open: false })
    void window.llama.setup.done().catch(() => {})
  }
}))

const isGoing = (job: DownloadJob): boolean => job.state === 'running' || job.state === 'queued'

/** Waits until `look` finds something in a store. It looks at once, and at every change. */
function found<S, T>(store: Watched<S>, look: (state: S) => T | null | undefined): Promise<T> {
  return new Promise((resolve, reject) => {
    let off = (): void => {}
    let over = false
    const check = (state: S): void => {
      if (over) return
      try {
        const value = look(state)
        if (value === null || value === undefined) return
        resolve(value)
      } catch (err) {
        reject(err as Error)
      }
      over = true
      off()
    }
    off = store.subscribe(check)
    check(store.getState())
    if (over) off()
  })
}
type Watched<S> = { getState: StoreApi<S>['getState']; subscribe: (listener: (state: S) => void) => () => void }

/** A repository can keep its files in folders. */
const isFile = (path: string, offer: Offer): boolean => path === offer.file || path.endsWith(`/${offer.file}`)

/** The latest job for each file of an offer: its model, and what reads images for it. The list has the newest first. */
export function jobsOf(offer: Offer, jobs: DownloadJob[]): DownloadJob[] {
  const its = jobs.filter((job) => job.repo === offer.repo && (isFile(job.file, offer) || /mmproj/i.test(job.file)))
  return its.filter((job, i) => its.findIndex((other) => other.file === job.file) === i)
}

/** The path of the model once all of it is on this computer. */
async function fetched(offer: Offer, wanted: () => boolean): Promise<string> {
  const here = alreadyHere(offer, useServerStore.getState().models)
  if (here) return here.path
  const going = useDownloadStore.getState().jobs.some((job) => job.repo === offer.repo && isFile(job.file, offer) && isGoing(job))
  if (!going) {
    const file = (await window.llama.downloads.files(offer.repo)).find((one) => isFile(one.path, offer))
    if (!file) throw new Error(`${offer.name} is no longer on Hugging Face under that name. Pick another one, or search for it under Models.`)
    if (!wanted()) throw new Stopped()
    const since = Date.now()
    await window.llama.downloads.start(offer.repo, file.path, file.size)
    await useDownloadStore.getState().refreshJobs()
    // Older tries stay in the list, and one of them could be a failure.
    return downloaded(offer, since - 1000, wanted)
  }
  return downloaded(offer, 0, wanted)
}

function downloaded(offer: Offer, since: number, wanted: () => boolean): Promise<string> {
  return found(useDownloadStore, ({ jobs }) => {
    if (!wanted()) throw new Stopped()
    const mine = jobsOf(offer, jobs).filter((job) => job.startedAt >= since || isGoing(job))
    const model = mine.find((job) => isFile(job.file, offer))
    if (model?.state === 'failed') throw new Error(model.error ?? 'The download stopped.')
    if (model?.state === 'cancelled') throw new Stopped()
    // It works without the file for images, so that one may fail.
    return model?.state === 'done' && !mine.some(isGoing) ? model.modelPath : null
  })
}

/** Integrated graphics or the processor, where only a test can tell. A test that fails is not in the way. */
async function compared(path: string, begins: () => void): Promise<RunsOn | null> {
  const graphics = useGraphicsStore.getState()
  await graphics.load()
  if (!useGraphicsStore.getState().view?.shared) return null
  begins()
  const view = await graphics.test(path)
  return view?.test ? view.uses : null
}

/** Starts the chosen model, and waits until it answers. */
async function started(): Promise<void> {
  const server = useServerStore.getState()
  // One model, also for someone who last used several.
  server.setLaunchMode('single')
  await server.start()
  const refused = useServerStore.getState().error
  if (refused) {
    server.clearError()
    throw new Error(refused)
  }
  await found(useServerStore, ({ status }) => {
    if (status?.phase === 'crashed') throw new Error(status.error ?? 'The model could not be started.')
    if (status?.phase === 'stopped') throw new Stopped()
    return status?.phase === 'ready' ? true : null
  })
}

/** The computer as the offers see it. */
export function computerOf(view: SetupView | null, shared: boolean, devices: { totalMiB: number }[]): Computer {
  const card = shared ? 0 : Math.max(0, ...devices.map((device) => device.totalMiB))
  return { cardMiB: card || null, ramMiB: (view?.ramBytes ?? 0) / (1024 * 1024) }
}

/** Models already on this computer that it can hold, the last used first. At most `most` of them. */
export function modelsHere(models: ModelEntryView[], computer: Computer, most = 3): ModelEntryView[] {
  const offered = starters(computer)
  return models
    .filter((model) => !model.isProjector && !model.error && model.hasChatTemplate && canHold(model.fileSize, computer))
    .filter((model) => !offered.some((offer) => alreadyHere(offer, [model])))
    .sort((a, b) => (b.lastUsedAt ?? 0) - (a.lastUsedAt ?? 0) || b.mtimeMs - a.mtimeMs)
    .slice(0, most)
}
