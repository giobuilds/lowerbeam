import { create } from 'zustand'
import { readList, thisComputer, type Computer, type SharedProfile } from '@shared/sharedProfile.js'
import { useServerStore } from './serverStore.js'

interface SharedState {
  /** Null until it was asked for. */
  list: SharedProfile[] | null
  computer: Computer | null
  loading: boolean
  error: string | null
  /** Gets the public list, once while the app is open. Nothing is asked of GitHub before this. */
  load: () => Promise<void>
}

/** Which computer this is, as shared profiles describe one. */
export async function readComputer(): Promise<Computer> {
  const [setup, graphics] = await Promise.all([window.llama.setup.state(), window.llama.graphics.state().catch(() => null)])
  return thisComputer(setup, graphics, useServerStore.getState().devices)
}

export const useSharedStore = create<SharedState>((set, get) => ({
  list: null,
  computer: null,
  loading: false,
  error: null,

  async load() {
    if (get().loading) return
    set({ loading: true, error: null })
    try {
      // The graphics can have changed since: another llama.cpp may see others.
      set({ computer: await readComputer() })
      if (!get().list) set({ list: readList(await window.llama.profiles.shared()) })
    } catch (err) {
      set({ error: (err as Error).message })
    } finally {
      set({ loading: false })
    }
  }
}))
