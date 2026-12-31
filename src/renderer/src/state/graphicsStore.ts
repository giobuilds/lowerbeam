import type { GraphicsView, RunsOn } from '@shared/types.js'
import { create } from 'zustand'
import { useServerStore } from './serverStore.js'

interface GraphicsStore {
  view: GraphicsView | null
  /** Whose turn it is in the test that is running. */
  step: RunsOn | null
  error: string | null
  load: () => Promise<void>
  test: (modelPath: string) => Promise<GraphicsView | null>
  cancel: () => Promise<void>
  use: (choice: RunsOn) => Promise<void>
}

/** Whether llama.cpp uses the integrated graphics or the processor. */
export const useGraphicsStore = create<GraphicsStore>((set) => {
  /** The devices the rest of the app plans with change with the choice. */
  const settle = async (change: Promise<GraphicsView>): Promise<GraphicsView | null> => {
    set({ error: null })
    try {
      const view = await change
      set({ view })
      await useServerStore.getState().refreshBinary()
      return view
    } catch (err) {
      set({ error: (err as Error).message })
      return null
    } finally {
      set({ step: null })
    }
  }
  return {
    view: null,
    step: null,
    error: null,

    async load() {
      try {
        set({ view: await window.llama.graphics.state() })
      } catch (err) {
        set({ error: (err as Error).message })
      }
    },

    test(modelPath) {
      set({ step: 'graphics' })
      return settle(window.llama.graphics.test(modelPath))
    },

    async cancel() {
      await window.llama.graphics.cancel()
    },

    async use(choice) {
      await settle(window.llama.graphics.use(choice))
    }
  }
})

export function subscribeToGraphics(): () => void {
  return window.llama.graphics.onStep((step) => useGraphicsStore.setState({ step }))
}
