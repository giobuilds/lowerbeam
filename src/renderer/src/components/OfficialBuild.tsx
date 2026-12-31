import { useEffect, useState } from 'react'
import type { DownloadChoice } from '@shared/llamaOffer.js'
import { downloadRecovery } from '@shared/llamaOffer.js'
import type { LlamaDownloadProgress } from '@shared/types.js'
import { useServerStore } from '../state/serverStore.js'
import { BUTTON, CARD, PRIMARY, Problem } from './page.js'

const said = (err: unknown): string => (err instanceof Error ? err.message : String(err))

/** Asks for a llama.cpp of the person's own, and uses it. */
export function useOwnBuild(): { pick: () => Promise<void>; error: string | null; clear: () => void } {
  const adopt = useServerStore((s) => s.adoptBinaries)
  const [error, setError] = useState<string | null>(null)
  const pick = async (): Promise<void> => {
    setError(null)
    try {
      const selected = await window.llama.official.pick()
      if (selected) adopt(selected)
    } catch (err) {
      setError(said(err))
    }
  }
  return { pick, error, clear: () => setError(null) }
}

/** How far a download of llama.cpp is. */
export function BuildProgress({ progress }: { progress: LlamaDownloadProgress | null }): React.JSX.Element {
  const received = progress?.received ?? 0
  const total = progress?.total ?? 0
  const percent = total > 0 ? Math.min(100, Math.round((received / total) * 100)) : 0
  return (
    <div>
      <div role="progressbar" aria-label="Downloading llama.cpp" aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent} className="h-1.5 overflow-hidden rounded-full bg-raised">
        <div className="h-full rounded-full bg-accent" style={{ width: `${percent}%` }} />
      </div>
      <p className="mt-1 text-xs text-muted">{total > 0 && received >= total ? 'Checking it…' : total > 0 ? `${megabytes(received)} of ${megabytes(total)}` : 'Contacting GitHub…'}</p>
    </div>
  )
}

/** Offers the official Vulkan or CPU build. Nothing is requested until Download. */
export function OfficialBuild({ onClose }: { onClose?: () => void }): React.JSX.Element {
  const adopt = useServerStore((s) => s.adoptBinaries)
  const [backend, setBackend] = useState<DownloadChoice['backend']>('vulkan')
  const [busy, setBusy] = useState(false)
  const [progress, setProgress] = useState<LlamaDownloadProgress | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [choice, setChoice] = useState<DownloadChoice>({ backend: 'vulkan', channel: 'pinned' })
  const own = useOwnBuild()

  useEffect(() => window.llama.official.onProgress(setProgress), [])

  const run = async (next: DownloadChoice): Promise<void> => {
    setChoice(next)
    setBackend(next.backend)
    setError(null)
    setBusy(true)
    setProgress(null)
    try {
      adopt(await window.llama.official.install(next))
      onClose?.()
    } catch (err) {
      setError(said(err))
    } finally {
      setBusy(false)
    }
  }

  const recovery = error ? downloadRecovery(error, choice) : null
  const other = (label: string, next: DownloadChoice): React.JSX.Element => (
    <button type="button" disabled={busy} onClick={() => void run(next)} className={BUTTON}>{label}</button>
  )
  return (
    <section className={`${CARD} flex flex-col gap-3 p-3.5 text-[13px]`}>
      <p>Download the official llama.cpp build from GitHub, about 30 MB.</p>
      <div role="radiogroup" aria-label="It runs on" className="flex gap-4">
        {([['vulkan', 'Graphics card', 'Vulkan: AMD, Intel and NVIDIA, with the driver you have'], ['cpu', 'Processor', 'The CPU build']] as const).map(([value, label, title]) => (
          <label key={value} title={title} className="flex items-center gap-1.5">
            <input type="radio" name="llama-backend" checked={backend === value} disabled={busy} onChange={() => setBackend(value)} className="accent-accent" />
            {label}
          </label>
        ))}
      </div>
      {busy && <BuildProgress progress={progress} />}
      {(error ?? own.error) && <Problem>{error ?? own.error}</Problem>}
      <div className="flex flex-wrap gap-2">
        {busy
          ? <button type="button" onClick={() => void window.llama.official.cancel()} className={BUTTON}>Cancel</button>
          : <button type="button" onClick={() => void run({ backend, channel: 'pinned' })} className={PRIMARY}>Download</button>}
        {recovery?.retry && other('Try again', choice)}
        {recovery?.newest && other('Download the newest build', { backend: choice.backend, channel: 'newest' })}
        {recovery?.cpu && other('Download the CPU build', { backend: 'cpu', channel: 'pinned' })}
        <button type="button" disabled={busy} onClick={() => void own.pick()} className={BUTTON}>Use my own…</button>
        {onClose && !busy && <button type="button" onClick={onClose} className={BUTTON}>Close</button>}
      </div>
    </section>
  )
}

/** The llama.cpp that comes with the app did not start. In the Linux packages a download is offered under it. */
export function IncludedMissing(): React.JSX.Element {
  const own = useOwnBuild()
  return (
    <div className="flex flex-col items-start gap-2 text-[13px]">
      <Problem>The llama.cpp that comes with Lowerbeam did not start. Reinstall Lowerbeam, or use your own.</Problem>
      <button type="button" onClick={() => void own.pick()} className={BUTTON}>Use my own…</button>
      {own.error && <Problem onDismiss={own.clear}>{own.error}</Problem>}
    </div>
  )
}

function megabytes(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
}
