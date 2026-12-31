import { useEffect, useState } from 'react'
import { computerTitle, matching, modelTitle, PROFILES_PAGE, sameGraphics, tokensASecond, type SharedProfile } from '@shared/sharedProfile.js'
import { useSharedStore } from '../state/sharedStore.js'

/**
 * What people with a computer like this one run, and how fast it is there.
 * The list is fetched when this is opened, not before.
 */
export function MatchingProfiles({ model, picked, onPick, disabled }: {
  /** Only profiles for this file. Without it, the best one of each model. */
  model?: { fileName: string; fileSize: number }
  picked: SharedProfile | null
  onPick: (profile: SharedProfile) => void
  disabled?: boolean
}): React.JSX.Element {
  const [open, setOpen] = useState(picked !== null)
  const { list, computer, loading, error, load } = useSharedStore()
  useEffect(() => {
    if (open) void load()
  }, [open, load])

  const rows = open && list && computer ? matching(list, computer, model) : []
  return (
    <div className="flex flex-col gap-2">
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="self-start text-[13px] text-accent hover:underline">
        {open ? 'Hide matching profiles' : 'Use a matching profile'}
      </button>
      {open && error && <p role="alert" className="text-xs text-rose-300">{error}</p>}
      {open && loading && <p role="status" className="text-xs text-muted">Looking for computers like this one…</p>}
      {open && !loading && !error && rows.length === 0 && (
        <p role="status" className="text-xs text-muted">
          {model ? 'Nobody with a computer like this one has shared this model yet.' : 'Nobody with a computer like this one has shared a profile yet.'}
        </p>
      )}
      {rows.length > 0 && computer && (
        <fieldset className="divide-y divide-edge overflow-hidden rounded-lg border border-edge bg-panel">
          <legend className="sr-only">Matching profiles</legend>
          {rows.map((one, i) => (
            <label key={i} className="flex cursor-pointer items-center gap-3 px-3.5 py-2.5 hover:bg-hover">
              <input type="radio" name="shared-profile" disabled={disabled} checked={picked === one} onChange={() => onPick(one)} className="size-4 shrink-0 accent-accent" />
              <span className="min-w-0 flex-1">
                <span className="block text-[13px] font-semibold">{computerTitle(one)}</span>
                <span className="block text-xs text-muted">
                  {[!model && modelTitle(one.file), tokensASecond(one.speed), one.context && `${one.context.toLocaleString()} tokens of context`].filter(Boolean).join(' · ')}
                </span>
              </span>
              {!model && i === 0 && sameGraphics(one, computer) && <span className="shrink-0 rounded-full border border-edge px-2 py-0.5 text-[11px] text-muted">Closest match</span>}
            </label>
          ))}
        </fieldset>
      )}
      {open && list && (
        <button type="button" onClick={() => void window.llama.reader.openExternal(PROFILES_PAGE)} className="self-start text-xs text-muted hover:text-accent hover:underline">
          See all of them on GitHub
        </button>
      )}
    </div>
  )
}
