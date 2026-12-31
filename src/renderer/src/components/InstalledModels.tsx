import { useState } from 'react'
import type { ModelEntryView } from '@shared/types.js'
import { useServerStore } from '../state/serverStore.js'
import { Icon } from './Icon.js'
import { ITEM } from './ModelChip.js'
import { modelTitle } from './modelTitle.js'
import { BUTTON, IconButton, ROWS, Section } from './page.js'
import { Popover } from './Popover.js'
import { UseModel, useServed } from './UseModel.js'

export const sizeOf = (bytes: number): string => (bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.round(bytes / 1e6)} MB`)

/** The models on this computer. A name opens that model's own page. */
export function InstalledModels({ onOpen }: { onOpen: (path: string) => void }): React.JSX.Element {
  const models = useServerStore((s) => s.models)
  const loading = useServerStore((s) => s.modelsLoading)
  const { loadModels, addModelDir } = useServerStore.getState()
  const [note, setNote] = useState<{ text: string; failed: boolean } | null>(null)

  // What makes a model see is part of it, and goes with it.
  const shown = models
    .filter((model) => !model.isProjector || !models.some((other) => other.projectorPath === model.path))
    .sort((a, b) => (b.lastUsedAt ?? 0) - (a.lastUsedAt ?? 0) || b.fileSize - a.fileSize)

  const openFile = async (): Promise<void> => {
    const path = await window.llama.dialog.pickModelFile()
    if (path) onOpen(path)
  }

  return (
    <Section
      title="On this machine"
      aside={
        <>
          {note && <span role={note.failed ? 'alert' : 'status'} className={`min-w-0 truncate text-xs ${note.failed ? 'text-rose-300' : 'text-muted'}`} title={note.text}>{note.text}</span>}
          <Popover kind="menu" label="Add a model you have" title="Add a model you have" below="right" className="w-44 p-1" button={<Icon name="plus" />} buttonClass="grid size-7 place-items-center rounded-md text-muted hover:bg-hover hover:text-text">
            {(close) => (
              <>
                <button type="button" role="menuitem" onClick={() => { close(); void addModelDir() }} className={ITEM}>Add a folder…</button>
                <button type="button" role="menuitem" onClick={() => { close(); void openFile() }} className={ITEM}>Open a file…</button>
              </>
            )}
          </Popover>
          <IconButton icon="retry" label="Look again" spin={loading} onClick={() => void loadModels(true)} />
        </>
      }
    >
      <ul className={ROWS}>
        {shown.length === 0 && <li className="px-3.5 py-3 text-[13px] text-muted">{loading ? 'Looking…' : 'No models yet.'}</li>}
        {shown.map((model) => <ModelRow key={model.path} model={model} name={modelTitle(model, shown)} onOpen={() => onOpen(model.path)} onNote={setNote} />)}
      </ul>
    </Section>
  )
}

function ModelRow({ model, name, onOpen, onNote }: { model: ModelEntryView; name: string; onOpen: () => void; onNote: (note: { text: string; failed: boolean } | null) => void }): React.JSX.Element {
  const removeModel = useServerStore((s) => s.removeModel)
  const served = useServed(model.path)
  const [asking, setAsking] = useState(false)
  const [busy, setBusy] = useState(false)
  const runs = !model.isProjector && !model.error

  const remove = async (): Promise<void> => {
    setBusy(true)
    onNote(null)
    try {
      const freed = await removeModel(model.path)
      onNote({ text: freed > 0 ? `${sizeOf(freed)} freed` : 'The link is gone, the file is kept', failed: false })
    } catch (err) {
      onNote({ text: (err as Error).message, failed: true })
      setBusy(false)
      setAsking(false)
    }
  }

  return (
    <li className="flex min-h-13 items-center gap-2 px-3.5 py-1.5 text-[13px]">
      <div className="min-w-0 flex-1" title={model.path}>
        {runs ? <button type="button" onClick={onOpen} className="block max-w-full truncate text-left font-semibold hover:underline">{name}</button> : <span className="block truncate font-semibold">{name}</span>}
        <span className="block truncate text-xs text-muted">
          {[model.isProjector ? 'Lets a model read images' : model.quant, sizeOf(model.fileSize)].filter(Boolean).join(' · ')}
          {model.error && <span className="text-rose-300" title={model.error}> · Cannot be read</span>}
          {(model.copies ?? 1) > 1 && <span className="text-amber-200"> · Duplicate</span>}
        </span>
      </div>
      {asking ? (
        <>
          <button type="button" disabled={busy} onClick={() => void remove()} className={`${BUTTON} text-rose-300`}>{busy ? 'Deleting…' : `Delete ${sizeOf(model.fileSize)}`}</button>
          <button type="button" disabled={busy} onClick={() => setAsking(false)} className={BUTTON}>Keep</button>
        </>
      ) : (
        <>
          {runs && <UseModel path={model.path} />}
          <IconButton icon="trash" danger label={`Delete ${name}`} title={served ? 'Stop it first' : 'Delete'} disabled={served !== null} onClick={() => setAsking(true)} />
        </>
      )}
    </li>
  )
}
