import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { EMPTY_MEMORY_NOTES, MEMORY_NOTE_CHARS, USER_NOTE_CHARS, clampNote, noteChars, type MemoryNotes as Notes } from '@shared/memoryNote.js'
import { useChatStore } from '../state/chatStore.js'
import { INPUT, Problem, ROWS, Section } from './page.js'

/** Two notes that go with every chat and Work run. An empty one sends nothing. */
export function MemoryNotes(): React.JSX.Element {
  const [notes, setNotes] = useState<Notes>({ ...EMPTY_MEMORY_NOTES })
  const [error, setError] = useState('')
  const setMemoryNotes = useChatStore((s) => s.setMemoryNotes)
  const notesRef = useRef(notes)
  const ready = useRef(false)
  const leaving = useRef(false)

  const remember = (next: Notes): void => {
    notesRef.current = next
    setNotes(next)
  }
  const failed = (err: unknown): void => setError(err instanceof Error ? err.message : String(err))

  useEffect(() => {
    void window.llama.settings.memory().then((loaded) => {
      remember(loaded)
      ready.current = true
    }).catch(failed)
  }, [])

  // Leaving the page can blur a box after its text is already gone. Save the
  // notes that were typed, and ignore that late blur.
  useLayoutEffect(() => {
    leaving.current = false
    return () => {
      leaving.current = true
      if (ready.current) void window.llama.settings.setMemory(notesRef.current)
    }
  }, [])

  const save = (next: Notes): void => {
    if (leaving.current) return
    remember(next)
    setError('')
    void window.llama.settings.setMemory(next).then((saved) => {
      if (leaving.current) return
      remember(saved)
      setMemoryNotes(saved)
    }).catch(failed)
  }

  const note = (key: keyof Notes, label: string, hint: string, max: number): React.JSX.Element => (
    <label className="block px-3.5 pb-3 pt-2 text-[13px]">
      <span className="flex items-baseline font-medium">
        {label}
        {notes[key] && <span className="ml-auto text-xs font-normal tabular-nums text-muted">{Math.max(0, max - noteChars(notes[key])).toLocaleString()} left</span>}
      </span>
      <textarea
        aria-label={label}
        value={notes[key]}
        rows={2}
        placeholder={hint}
        onChange={(e) => remember({ ...notesRef.current, [key]: clampNote(e.target.value, max) })}
        onBlur={(e) => save({ ...notesRef.current, [key]: clampNote(e.target.value, max) })}
        className={`${INPUT} mt-1.5 block h-auto w-full resize-y py-1.5`}
      />
    </label>
  )
  return (
    <Section title="Memory notes" aside={<span className="text-xs text-muted">Sent with every chat and Work run</span>}>
      <div className="flex flex-col gap-2">
        {error && <Problem onDismiss={() => setError('')}>{error}</Problem>}
        <div className={ROWS}>
          {note('userNote', 'About you', 'Name, preferences, how you like answers written.', USER_NOTE_CHARS)}
          {note('memoryNote', 'About the work', 'Facts, decisions and names a new chat would not know.', MEMORY_NOTE_CHARS)}
        </div>
      </div>
    </Section>
  )
}
