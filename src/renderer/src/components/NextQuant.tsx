import { useState } from 'react'
import { useServerStore } from '../state/serverStore.js'
import { sizeOf } from './InstalledModels.js'
import { BUTTON, Problem } from './page.js'

/** A better copy of the model that is running, when the graphics memory it left free would hold it. */
export function NextQuant(): React.JSX.Element | null {
  const offer = useServerStore((s) => s.nextQuant)
  const running = useServerStore((s) => s.status?.config?.modelPath)
  const { runModel, dismissNextQuant } = useServerStore.getState()
  const [error, setError] = useState<string | null>(null)
  if (!offer || offer.forPath !== running) return null

  const download = async (): Promise<void> => {
    if (!offer.repo) return
    try {
      await window.llama.downloads.start(offer.repo, offer.path, offer.size)
      dismissNextQuant()
    } catch (err) {
      setError((err as Error).message)
    }
  }
  if (error) return <Problem onDismiss={() => { setError(null); dismissNextQuant() }}>{error}</Problem>
  return (
    <div role="status" className="flex items-center gap-2 rounded-lg border border-sky-800 bg-sky-950/40 px-3.5 py-2 text-[13px] text-sky-200">
      <p className="min-w-0 flex-1" title={`About ${(offer.extraMiB / 1024).toFixed(1)} GiB more, with ${(offer.freeMiB / 1024).toFixed(1)} GiB free.`}>
        <b className="font-semibold">{offer.quant}</b> of this model fits too: better answers, about {Math.round(offer.slower * 100)}% slower.
      </p>
      <button type="button" onClick={() => void (offer.repo ? download() : runModel(offer.path))} className={BUTTON}>
        {offer.repo ? `Download ${sizeOf(offer.size)}` : 'Use'}
      </button>
      <button type="button" onClick={dismissNextQuant} className={BUTTON}>Not now</button>
    </div>
  )
}
