import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import type { ThemeChoice } from '@shared/theme.js'
import type { NetworkView } from '@shared/network.js'
import {
  EMPTY_MEMORY_NOTES,
  MEMORY_NOTE_CHARS,
  USER_NOTE_CHARS,
  clampNote,
  estimateNoteTokens,
  memoryPromptTokens,
  noteChars,
  type MemoryNotes
} from '@shared/memoryNote.js'
import { applyTheme } from '../theme.js'
import { useChatStore } from '../state/chatStore.js'
import { useSetupStore } from '../state/setupStore.js'
import { useDictationStore } from '../state/dictationStore.js'
import { gb } from './Dictate.js'

/**
 * Settings for the app itself.
 *
 * One page, opened from the column on the left. Appearance is the first
 * section. Later choices go here as further sections, not as new windows.
 */
export function AppSettings(): React.JSX.Element {
  return (
    <div className="flex h-full min-h-0 flex-col" aria-labelledby="appsettings-title">
      <header className="border-b border-edge px-5 py-3">
        <h1 id="appsettings-title" className="text-sm font-semibold">Settings</h1>
        <p className="text-[11px] text-muted">Choices for this app, kept on this machine</p>
      </header>

      <div className="min-h-0 flex-1 space-y-5 overflow-y-auto p-5">
        <Appearance />
        <Memory />
        <Network />
        <Dictation />
        <SetupAgain />
      </div>
    </div>
  )
}

const APPEARANCE: { choice: ThemeChoice; label: string; hint: string }[] = [
  { choice: 'system', label: 'Follow the system', hint: 'Use the desktop’s light or dark setting.' },
  { choice: 'light', label: 'Light', hint: 'Light colours, whatever the desktop is using.' },
  { choice: 'dark', label: 'Dark', hint: 'The dark colours, whatever the desktop is using.' }
]

function Appearance(): React.JSX.Element {
  const [theme, setTheme] = useState<ThemeChoice>('system')
  const [error, setError] = useState('')

  useEffect(() => {
    void window.llama.settings.theme().then(setTheme).catch((e: unknown) => {
      setError(e instanceof Error ? e.message : String(e))
    })
  }, [])

  const choose = (choice: ThemeChoice): void => {
    // Paint first: the page should not wait for the shell to save the choice.
    setTheme(choice)
    applyTheme(choice)
    setError('')
    void window.llama.settings
      .setTheme(choice)
      .then((saved) => {
        setTheme(saved)
        applyTheme(saved)
      })
      .catch((e: unknown) => {
        setError(e instanceof Error ? e.message : String(e))
      })
  }

  return (
    <section className="rounded border border-edge bg-ink/40 p-3">
      <h2 className="text-xs font-semibold text-slate-200">Appearance</h2>
      <fieldset className="mt-2 space-y-2">
        <legend className="sr-only">Appearance</legend>
        {APPEARANCE.map((option) => (
          <label key={option.choice} className="flex cursor-pointer items-start gap-2">
            <input
              type="radio"
              name="appearance"
              className="mt-0.5"
              checked={theme === option.choice}
              onChange={() => choose(option.choice)}
            />
            <span>
              <span className="block text-sm text-slate-100">{option.label}</span>
              <span className="block text-[11px] text-muted">{option.hint}</span>
            </span>
          </label>
        ))}
      </fieldset>
      {error && <p className="mt-2 text-[11px] text-rose-200">{error}</p>}
    </section>
  )
}

function Dictation(): React.JSX.Element | null {
  const view = useDictationStore((s) => s.view)
  const error = useDictationStore((s) => s.error)
  const { load, download, cancelDownload, remove } = useDictationStore.getState()

  useEffect(() => void load(), [load])

  if (!view) return null
  const [label, act] = view.downloading ? ['Cancel', cancelDownload] : view.ready ? ['Delete', () => void remove()] : ['Download', () => void download()]
  return (
    <section className="flex items-center gap-3 rounded border border-edge bg-ink/40 p-3">
      <div className="min-w-0 flex-1">
        <h2 className="text-xs font-semibold text-slate-200">Dictation</h2>
        <p className="mt-1 text-[11px] text-muted">
          {view.ready
            ? `${view.model} writes down what you say, on this computer. It takes ${gb(view.size)} on the disk.`
            : view.downloading
              ? `Downloading ${view.model}: ${gb(view.received)} of ${gb(view.size)}.`
              : `Talk instead of typing. It needs a speech model, ${view.model}: a download of ${gb(view.size)}.`}
        </p>
        {error && <p role="alert" className="mt-1 text-[11px] text-rose-200">{error}</p>}
      </div>
      <button type="button" onClick={act} className="rounded border border-edge px-3 py-1.5 text-xs hover:border-accent">
        {label}<span className="sr-only"> the speech model</span>
      </button>
    </section>
  )
}

function SetupAgain(): React.JSX.Element {
  return (
    <section className="flex items-center gap-3 rounded border border-edge bg-ink/40 p-3">
      <div className="min-w-0 flex-1">
        <h2 className="text-xs font-semibold text-slate-200">Setup</h2>
        <p className="mt-1 text-[11px] text-muted">What this computer has, and a model that suits it.</p>
      </div>
      <button type="button" onClick={() => void useSetupStore.getState().again()} className="rounded border border-edge px-3 py-1.5 text-xs hover:border-accent">
        Run again
      </button>
    </section>
  )
}

function Memory(): React.JSX.Element {
  const [notes, setNotes] = useState<MemoryNotes>({ ...EMPTY_MEMORY_NOTES })
  const [error, setError] = useState('')
  const setMemoryNotes = useChatStore((s) => s.setMemoryNotes)
  const notesRef = useRef(notes)
  const ready = useRef(false)
  const leaving = useRef(false)

  const remember = (next: MemoryNotes): void => {
    notesRef.current = next
    setNotes(next)
  }

  useEffect(() => {
    void window.llama.settings.memory().then((loaded) => {
      remember(loaded)
      ready.current = true
    }).catch((e: unknown) => {
      setError(e instanceof Error ? e.message : String(e))
    })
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

  const save = (next: MemoryNotes): void => {
    if (leaving.current) return
    remember(next)
    setError('')
    void window.llama.settings
      .setMemory(next)
      .then((saved) => {
        if (leaving.current) return
        remember(saved)
        setMemoryNotes(saved)
      })
      .catch((e: unknown) => {
        setError(e instanceof Error ? e.message : String(e))
      })
  }

  const totalTokens = memoryPromptTokens(notes)

  return (
    <section className="rounded border border-edge bg-ink/40 p-3">
      <h2 className="text-xs font-semibold text-slate-200">Memory</h2>
      <p className="mt-1 text-[11px] leading-snug text-muted">
        Short notes sent at the start of every chat and Work run. Kept on this machine. Leave a box empty to send nothing. Caps keep a small model’s context from filling up.
      </p>
      <NoteField
        label="About you"
        hint="Name, preferences, how you like answers written."
        value={notes.userNote}
        max={USER_NOTE_CHARS}
        onChange={(userNote) => remember({ ...notesRef.current, userNote })}
        onSave={(userNote) => save({ ...notesRef.current, userNote })}
      />
      <NoteField
        label="About the work"
        hint="Project facts, decisions and names a new chat would otherwise forget."
        value={notes.memoryNote}
        max={MEMORY_NOTE_CHARS}
        onChange={(memoryNote) => remember({ ...notesRef.current, memoryNote })}
        onSave={(memoryNote) => save({ ...notesRef.current, memoryNote })}
      />
      <p className="mt-2 text-[11px] text-muted">
        {totalTokens > 0
          ? `About ${totalTokens.toLocaleString()} tokens sent with every session.`
          : 'Nothing is sent while both notes are empty.'}
      </p>
      {error && <p className="mt-2 text-[11px] text-rose-200">{error}</p>}
    </section>
  )
}

function NoteField({
  label,
  hint,
  value,
  max,
  onChange,
  onSave
}: {
  label: string
  hint: string
  value: string
  max: number
  onChange: (text: string) => void
  onSave: (text: string) => void
}): React.JSX.Element {
  const used = noteChars(value)
  const left = Math.max(0, max - used)
  return (
    <label className="mt-3 block">
      <span className="flex items-baseline gap-2 text-[11px] font-medium text-muted">
        {label}
        <span className="ml-auto font-normal">
          {left} left · ~{estimateNoteTokens(value)} tokens
        </span>
      </span>
      <textarea
        aria-label={label}
        value={value}
        rows={3}
        onChange={(e) => onChange(clampNote(e.target.value, max))}
        onBlur={(e) => onSave(clampNote(e.target.value, max))}
        placeholder={hint}
        className="mt-1 w-full resize-y rounded border border-field bg-ink px-2 py-1.5 text-xs outline-none focus:border-accent"
      />
    </label>
  )
}

function Network(): React.JSX.Element {
  const [offline, setOffline] = useState(false)
  const [error, setError] = useState('')

  useEffect(() => {
    let stop = (): void => {}
    void window.llama.network
      .get()
      .then((view) => setOffline(view.offline))
      .catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)))
    stop = window.llama.network.onChanged((view: NetworkView) => setOffline(view.offline))
    return () => stop()
  }, [])

  const choose = (next: boolean): void => {
    setOffline(next)
    setError('')
    void window.llama.network
      .setOffline(next)
      .then((view) => setOffline(view.offline))
      .catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)))
  }

  return (
    <section className="rounded border border-edge bg-ink/40 p-3">
      <h2 className="text-xs font-semibold text-slate-200">Network</h2>
      <label className="mt-2 flex cursor-pointer items-start gap-2">
        <input
          type="checkbox"
          className="mt-0.5"
          checked={offline}
          onChange={(e) => choose(e.target.checked)}
        />
        <span>
          <span className="block text-sm text-slate-100">Offline</span>
          <span className="block text-[11px] text-muted">
            Stop every request Lowerbeam makes: update checks, the official llama.cpp build, Hugging Face, web search, pages a model fetches, and MCP servers on the web. An MCP server in the sandbox has no internet either. A link you open, commands in Work that you allowed the network, and an MCP server that runs outside the sandbox, can still reach the internet. The model on this machine is unchanged.
          </span>
        </span>
      </label>
      {error && <p className="mt-2 text-[11px] text-rose-200">{error}</p>}
    </section>
  )
}
