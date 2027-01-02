import { create } from 'zustand'
import type { Effort } from '@shared/effort.js'

interface EffortState {
  effort: Effort
  load: () => Promise<void>
  /** From the next request on, in Chat and in Work. */
  choose: (effort: Effort) => Promise<void>
}

/** The one choice that the message box and Settings both show. */
export const useEffortStore = create<EffortState>((set) => ({
  effort: 'auto',
  load: async () => set({ effort: await window.llama.settings.effort() }),
  choose: async (effort) => set({ effort: await window.llama.settings.setEffort(effort) })
}))
