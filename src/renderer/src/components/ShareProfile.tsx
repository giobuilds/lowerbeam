import { useEffect, useState } from 'react'
import { createPortal } from 'react-dom'
import { repoOf } from '@shared/nextQuant.js'
import { profileLines, profileToShare, shareUrl, type SharedProfile } from '@shared/sharedProfile.js'
import type { LaunchProfileView } from '@shared/types.js'
import { measureSpeed, useServerStore } from '../state/serverStore.js'
import { readComputer } from '../state/sharedStore.js'
import { useDialog } from './useDialog.js'

/** The button that shares a launch that worked, and the window that shows what of it is sent. */
export function ShareProfile({ launch }: { launch: LaunchProfileView }): React.JSX.Element {
  const [open, setOpen] = useState(false)
  return (
    <>
      <button type="button" onClick={() => setOpen(true)} title="Share these settings and their speed. You see what is sent first." className="text-[11px] text-muted hover:text-slate-200">
        Share
      </button>
      {open && createPortal(<ShareDialog launch={launch} onClose={() => setOpen(false)} />, document.body)}
    </>
  )
}

/** Its speed is measured now, so only the model that is running can be shared. */
async function toShare(launch: LaunchProfileView): Promise<SharedProfile> {
  const { status, binary, devices } = useServerStore.getState()
  const running = status?.phase === 'ready' && !status.adopted && status.config?.modelPath === launch.modelPath
  const speed = running ? await measureSpeed() : null
  // Settings are remembered by the name and size of a file.
  const bytes = Number(/:(\d+)$/.exec(launch.key)?.[1])
  if (!running || !binary || !bytes) throw new Error('Start this model first, so that its speed can be measured.')
  if (!speed) throw new Error('The speed could not be measured. Try again when the model has nothing else to do.')
  const [computer, jobs] = await Promise.all([readComputer(), window.llama.downloads.list().catch(() => [])])
  const made = profileToShare(launch, { computer, bytes, repo: repoOf(launch.modelPath, jobs), binary, device: devices[0] ?? null, speed })
  if ('problem' in made) throw new Error(made.problem)
  return made.profile
}

function ShareDialog({ launch, onClose }: { launch: LaunchProfileView; onClose: () => void }): React.JSX.Element {
  const panel = useDialog<HTMLDivElement>(onClose)
  const [profile, setProfile] = useState<SharedProfile | null>(null)
  const [error, setError] = useState<string | null>(null)
  const failed = (err: unknown): void => setError(err instanceof Error ? err.message : String(err))

  useEffect(() => {
    let open = true
    toShare(launch).then((made) => open && setProfile(made), (err) => open && failed(err))
    return () => {
      open = false
    }
  }, [launch])

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-6" onClick={onClose}>
      <div
        ref={panel}
        role="dialog"
        aria-modal="true"
        aria-labelledby="share-title"
        tabIndex={-1}
        onClick={(e) => e.stopPropagation()}
        className="flex max-h-full w-full max-w-md flex-col rounded-lg border border-edge bg-panel p-4 text-xs text-slate-300"
      >
        <h2 id="share-title" className="text-sm font-semibold text-slate-100">Share this profile</h2>
        <p className="mt-2 leading-relaxed">
          It helps people with a computer like yours pick a model.{!error && ' This is everything that is shared:'}
        </p>
        {profile ? (
          <dl className="mt-3 grid min-h-0 grid-cols-[auto_1fr] gap-x-4 gap-y-1 overflow-y-auto rounded border border-edge bg-ink/60 p-3">
            {profileLines(profile).map(([name, value]) => (
              <div key={name} className="contents">
                <dt className="text-muted">{name}</dt>
                <dd className="min-w-0 break-words text-slate-100">{value}</dd>
              </div>
            ))}
          </dl>
        ) : (
          !error && <p role="status" className="mt-3 rounded border border-edge bg-ink/60 p-3 text-muted">Measuring the speed…</p>
        )}
        {error && <p role="alert" className="mt-3 text-rose-200">{error}</p>}
        <p className="mt-3 leading-relaxed text-muted">
          It is posted on GitHub, so you need an account there, and your GitHub name shows on the post. You can still
          change or cancel it there. The list that Lowerbeam reads has no names in it.
        </p>
        <div className="mt-4 flex justify-end gap-2">
          <button type="button" onClick={onClose} className="rounded border border-edge px-3 py-1 text-muted hover:text-slate-200">
            Cancel
          </button>
          <button
            type="button"
            disabled={!profile}
            onClick={() => profile && void window.llama.reader.openExternal(shareUrl(profile)).then(onClose, failed)}
            className="rounded bg-accent px-3 py-1 font-medium text-ink disabled:opacity-40"
          >
            Continue on GitHub
          </button>
        </div>
      </div>
    </div>
  )
}
