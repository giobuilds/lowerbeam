import { useEffect } from 'react'
import { create } from 'zustand'
import type { Frame, LookChoice } from '@shared/shortcuts.js'

interface FrameState {
  /** What the window is now. Null until that is known. */
  frame: Frame | null
  ask: () => Promise<void>
  /** Gives the window another desktop's look, at once and from then on. */
  choose: (look: LookChoice) => Promise<void>
}

/** index.css keys everything off these. */
function paint(frame: Frame): void {
  const root = document.documentElement
  root.dataset.look = frame.look
  root.toggleAttribute('data-mica', frame.mica)
  root.toggleAttribute('data-bare', !frame.edged)
  root.toggleAttribute('data-filled', frame.maximized || frame.fullscreen)
}

const UNKNOWN: Frame = { look: 'neutral', chosen: 'auto', edged: true, mica: false, maximized: false, fullscreen: false }

export const useFrameStore = create<FrameState>((set, get) => {
  const show = (frame: Frame): void => {
    paint(frame)
    set({ frame })
  }
  return {
    frame: null,
    ask: async () => {
      try {
        show(await window.llama.frame.state())
      } catch {
        if (!get().frame) set({ frame: UNKNOWN })
      }
    },
    choose: async (look) => show(await window.llama.frame.setLook(look))
  }
})

/** The window as it is. It is asked again when its size changes, which is when that can change. */
export function useFrame(): Frame | null {
  const ask = useFrameStore((s) => s.ask)
  useEffect(() => {
    let later = 0
    const resized = (): void => {
      window.clearTimeout(later)
      later = window.setTimeout(() => void ask(), 60)
    }
    void ask()
    window.addEventListener('resize', resized)
    return () => {
      window.clearTimeout(later)
      window.removeEventListener('resize', resized)
    }
  }, [ask])
  return useFrameStore((s) => s.frame)
}
