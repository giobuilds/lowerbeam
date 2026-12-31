import { useServerStore } from '../state/serverStore.js'
import { MatchingProfiles } from './MatchingProfiles.js'

/** What others run a model with, until it has started here: what worked on this computer counts more. */
export function SharedProfileNote({ disabled }: { disabled: boolean }): React.JSX.Element | null {
  const shared = useServerStore((s) => s.shared)
  const applied = useServerStore((s) => s.sharedApplied)
  const profile = useServerStore((s) => s.profile)
  const take = useServerStore((s) => s.takeShared)
  const model = useServerStore((s) => s.models.find((one) => one.path === s.draft.modelPath))
  if (!model || profile) return null

  return (
    <div className="flex flex-col gap-1.5">
      <MatchingProfiles key={model.path} model={model} picked={applied ? shared : null} onPick={take} disabled={disabled} />
      {shared && (
        <p role="status" className="text-[11px] leading-snug text-muted">
          {applied ? 'These settings are from a shared profile. After the start, Lowerbeam compares the speed.' : 'Changed since you took them from a shared profile.'}
        </p>
      )}
    </div>
  )
}
