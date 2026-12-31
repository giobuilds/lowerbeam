import { useEffect, useLayoutEffect, useRef, type RefObject } from 'react'
import { flushSync } from 'react-dom'
import { insertSpoken } from '@shared/spoken.js'
import { useDictationStore } from '../state/dictationStore.js'

/** Writes what is dictated into a message box, at its cursor. Leaving the box ends it. */
export function useDictation(
  box: string,
  ref: RefObject<HTMLTextAreaElement | null>,
  setText: (text: string) => void
): { active: boolean } {
  const active = useDictationStore((s) => s.box === box)
  const caret = useRef<number | null>(null)
  const write = useRef(setText)
  write.current = setText

  useEffect(() => {
    void useDictationStore.getState().load()
    const off = window.llama.dictation.onText((spoken) => {
      const el = ref.current
      if (!el || useDictationStore.getState().box !== box) return
      const next = insertSpoken(el.value, el.selectionStart, el.selectionEnd, spoken)
      caret.current = next.caret
      // Written before the next word comes, and before a message that waits for it is sent.
      flushSync(() => write.current(next.text))
    })
    return () => {
      off()
      const store = useDictationStore.getState()
      if (store.box === box) store.cancel()
      if (store.asking === box) store.close()
    }
  }, [box, ref])

  // React puts the cursor at the end when it writes the text.
  useLayoutEffect(() => {
    const el = ref.current
    if (caret.current === null || !el) return
    el.setSelectionRange(caret.current, caret.current)
    caret.current = null
  })

  return { active }
}
