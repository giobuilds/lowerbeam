import { create } from 'zustand'
import type { DownloadJob, HfFile, HfModel, RemoteFit } from '@shared/types.js'
import { recommendedQuant } from '@shared/moeFit.js'
import { useServerStore } from './serverStore.js'

/** The files of a repository, and what is known of how they fit, by path. */
export interface Look {
  files: HfFile[]
  fits: Record<string, RemoteFit>
}

const byFile = (fits: RemoteFit[]): Look['fits'] => Object.fromEntries(fits.map((fit) => [fit.file, fit]))

/** A few at a time, so that the one someone opens meanwhile does not wait for the rest. */
const AT_ONCE = 3
let looking = 0
let waiting: string[] = []
/** Also those that could not be read. They are not asked again until the next search. */
let asked = new Set<string>()

interface DownloadState {
  query: string
  results: HfModel[]
  searching: boolean
  /** Repo whose file list is expanded, and its GGUF files. */
  expanded: string | null
  files: HfFile[]
  filesLoading: boolean
  /** Fit estimate per file in the expanded repo, keyed by file path. */
  fits: Record<string, RemoteFit>
  fitsLoading: boolean
  sortBy: 'size' | 'fit' | 'speed'
  onlyFitting: boolean
  /** MTP heads and speculative drafts are hidden. Off shows them. */
  chatOnly: boolean
  jobs: DownloadJob[]
  error: string | null
  /** What was found about the results that have been in view. */
  looks: Record<string, Look>

  setQuery: (q: string) => void
  search: () => Promise<void>
  expand: (repo: string) => Promise<void>
  /** Find out the size of a result and whether it fits, once. */
  look: (repo: string) => void
  setSortBy: (by: 'size' | 'fit' | 'speed') => void
  setOnlyFitting: (only: boolean) => void
  setChatOnly: (chatOnly: boolean) => void
  start: (repo: string, file: HfFile) => Promise<void>
  cancel: (id: string) => Promise<void>
  forget: (id: string) => Promise<void>
  clearFinished: () => Promise<void>
  refreshJobs: () => Promise<void>
  clearError: () => void
}

export const useDownloadStore = create<DownloadState>((set, get) => ({
  query: '',
  results: [],
  searching: false,
  expanded: null,
  files: [],
  filesLoading: false,
  fits: {},
  fitsLoading: false,
  sortBy: 'fit',
  onlyFitting: false,
  chatOnly: true,
  jobs: [],
  error: null,
  looks: {},

  setQuery(query) {
    set({ query })
  },

  async search() {
    set({ searching: true, error: null })
    try {
      const results = await window.llama.downloads.search(get().query, get().chatOnly)
      waiting = []
      asked = new Set()
      set({ results, looks: {}, expanded: null, files: [] })
    } catch (err) {
      set({ error: (err as Error).message })
    } finally {
      set({ searching: false })
    }
  },

  async expand(repo) {
    if (get().expanded === repo) {
      set({ expanded: null, files: [] })
      return
    }
    const seen = get().looks[repo]
    set({ expanded: repo, files: seen?.files ?? [], fits: seen?.fits ?? {}, filesLoading: !seen, error: null })
    try {
      const files = seen?.files ?? (await window.llama.downloads.files(repo))
      // Guard against a slower earlier request landing after a newer one.
      if (get().expanded !== repo) return
      if (files.every((file) => file.isProjector || (seen?.fits[file.path]?.verdict ?? 'unknown') !== 'unknown')) return
      set({ files, filesLoading: false, fitsLoading: true })

      // Fit estimates need a ranged fetch of the model header, so they arrive
      // after the file list rather than blocking it.
      const fits = await window.llama.downloads.fit(repo)
      if (get().expanded !== repo) return
      const all = byFile(fits)
      set((s) => ({ fits: all, looks: { ...s.looks, [repo]: { files, fits: all } } }))
    } catch (err) {
      set({ error: (err as Error).message })
    } finally {
      // Another may have been opened since, and still be loading.
      if (get().expanded === repo || get().expanded === null) set({ filesLoading: false, fitsLoading: false })
    }
  },

  look(repo) {
    if (asked.has(repo) || get().looks[repo]) return
    asked.add(repo)
    waiting.push(repo)
    lookOn()
  },

  setSortBy(sortBy) {
    set({ sortBy })
  },

  setOnlyFitting(onlyFitting) {
    set({ onlyFitting })
  },

  setChatOnly(chatOnly) {
    set({ chatOnly })
    void get().search()
  },

  async start(repo, file) {
    set({ error: null })
    try {
      await window.llama.downloads.start(repo, file.path, file.size)
      await get().refreshJobs()
    } catch (err) {
      set({ error: (err as Error).message })
    }
  },

  async cancel(id) {
    try {
      await window.llama.downloads.cancel(id)
      // One that was still waiting ends at once, without an event of its own.
      await get().refreshJobs()
    } catch (err) {
      set({ error: (err as Error).message })
    }
  },

  /** Remove one entry from the list. The downloaded file is untouched. */
  async forget(id) {
    set((s) => ({ jobs: s.jobs.filter((j) => j.id !== id) }))
    try {
      await window.llama.downloads.forget(id)
    } catch (err) {
      set({ error: (err as Error).message })
      await get().refreshJobs()
    }
  },

  async clearFinished() {
    set((s) => ({ jobs: s.jobs.filter((j) => j.state === 'running' || j.state === 'queued') }))
    try {
      await window.llama.downloads.clearFinished()
    } catch (err) {
      set({ error: (err as Error).message })
      await get().refreshJobs()
    }
  },

  async refreshJobs() {
    try {
      set({ jobs: await window.llama.downloads.list() })
    } catch {
      // The list is a convenience; failing to read it is not worth an error.
    }
  },

  clearError() {
    set({ error: null })
  }
}))

function lookOn(): void {
  while (looking < AT_ONCE && waiting.length > 0) {
    const repo = waiting.shift()!
    const search = asked
    looking++
    void window.llama.downloads
      .look(repo)
      .then(({ files, fits }) => {
        // What was found since by opening it says more, and after another search nobody asks.
        if (search === asked) useDownloadStore.setState((s) => ({ looks: { [repo]: { files, fits: byFile(fits) }, ...s.looks } }))
      })
      // A result without a size says enough. Opening it says what is wrong.
      .catch(() => {})
      .finally(() => {
        looking--
        lookOn()
      })
  }
}

/**
 * The best choice is the largest quantisation that still fits entirely in
 * VRAM. When none do, a mixture of experts gets the sweet spot for this card
 * — IQ2_M or Q3 on about 8 GB, Q4_K_M on about 12 GB — rather than no
 * recommendation at all. `cardMiB` is total VRAM when the device reports it.
 */
export function recommendedFile(
  files: HfFile[],
  fits: Record<string, RemoteFit>,
  cardMiB: number | null = null
): string | null {
  return recommendedQuant(files, fits, cardMiB)
}

/** Push job updates from main into the store. */
export function subscribeToDownloads(): () => void {
  void useDownloadStore.getState().refreshJobs()
  return window.llama.downloads.onChanged((job) => {
    useDownloadStore.setState((s) => {
      const jobs = s.jobs.some((j) => j.id === job.id)
        ? s.jobs.map((j) => (j.id === job.id ? job : j))
        : [job, ...s.jobs]
      return { jobs }
    })
    // A finished download is a new model, so the library has to notice.
    if (job.state === 'done') void useServerStore.getState().loadModels(true)
  })
}
