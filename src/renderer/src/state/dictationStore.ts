import { create } from 'zustand'
import type { DictationView } from '@shared/types.js'

interface DictationStore {
  view: DictationView | null
  /** The message box that is dictated into. One at a time: there is one microphone. */
  box: string | null
  /** The message box that shows what dictation needs first. */
  asking: string | null
  /** Between the click and the microphone being on. */
  opening: boolean
  error: string | null

  load: () => Promise<void>
  /** The microphone button of a message box: on, or off again. */
  toggle: (box: string) => Promise<void>
  talk: (box: string) => Promise<void>
  /** Turns the microphone off, and resolves once the last of it is written down. */
  finish: () => Promise<void>
  /** Turns the microphone off, and forgets what is not written down yet. */
  cancel: () => void
  download: () => Promise<void>
  cancelDownload: () => void
  remove: () => Promise<void>
  close: () => void
}

export const useDictationStore = create<DictationStore>((set, get) => {
  /** Told of every change after the page asked once, so nothing has to be polled. */
  let listening = false
  let written: (() => void)[] = []
  /** The last dictation that was not this box's. What is said of it, and before it, does not end this one. */
  let before = 0

  const take = (view: DictationView): void => {
    const { view: shown, box } = get()
    // An answer that a newer change overtook.
    if (shown && view.talk < shown.talk) return
    // One that was dismissed does not come back with the next change.
    const error = view.error !== shown?.error ? view.error : null
    set({ view, ...(error ? { error } : {}) })
    if (view.phase !== 'idle') {
      // The microphone must not be on without a button that says so, as after a reload.
      if (view.phase === 'listening' && !box) void window.llama.dictation.cancel().catch(failed)
      return
    }
    if (!box || view.talk > before) over()
  }
  const over = (): void => {
    set({ box: null })
    const waiting = written
    written = []
    for (const done of waiting) done()
  }
  const failed = (err: unknown): void => set({ error: err instanceof Error ? err.message : String(err) })

  return {
    view: null,
    box: null,
    asking: null,
    opening: false,
    error: null,

    async load() {
      if (!listening) {
        listening = true
        window.llama.dictation.onChanged(take)
      }
      try {
        take(await window.llama.dictation.state())
      } catch (err) {
        failed(err)
      }
    },

    async toggle(box) {
      if (get().box) return void window.llama.dictation.stop().catch(failed)
      if (get().asking) return set({ asking: null })
      if (!get().view?.ready) return set({ asking: box, error: null })
      await get().talk(box)
    },

    async talk(box) {
      if (get().box || get().opening) return
      before = get().view?.talk ?? 0
      // Set first: its words can come before the answer does.
      set({ box, asking: null, opening: true, error: null })
      try {
        await window.llama.dictation.start()
      } catch (err) {
        over()
        failed(err)
      } finally {
        set({ opening: false })
      }
    },

    async finish() {
      if (!get().box) return
      const over = new Promise<void>((done) => written.push(done))
      await window.llama.dictation.stop().catch(failed)
      await over
    },

    cancel() {
      if (get().box) void window.llama.dictation.cancel().catch(failed)
    },

    async download() {
      set({ error: null })
      try {
        take(await window.llama.dictation.download())
      } catch (err) {
        failed(err)
      }
    },

    cancelDownload() {
      void window.llama.dictation.cancelDownload().catch(failed)
    },

    async remove() {
      set({ error: null })
      try {
        take(await window.llama.dictation.remove())
      } catch (err) {
        failed(err)
      }
    },

    close() {
      set({ asking: null, error: null })
    }
  }
})
