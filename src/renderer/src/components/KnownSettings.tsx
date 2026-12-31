import { comparisonLine } from '@shared/sharedProfile.js'
import type { ModelEntryView } from '@shared/types.js'
import { useServerStore } from '../state/serverStore.js'
import { MatchingProfiles } from './MatchingProfiles.js'
import { BUTTON, Row } from './page.js'
import { ShareProfile } from './ShareProfile.js'

const ago = (ts: number): string => {
  const mins = Math.floor((Date.now() - ts) / 60000)
  if (mins < 1) return 'just now'
  if (mins < 60) return `${mins} min ago`
  const hours = Math.floor(mins / 60)
  if (hours < 24) return `${hours} h ago`
  return new Date(ts).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' })
}

/**
 * Where the settings under it come from: the last time this model started
 * here, or someone with a computer like this one. What worked here counts
 * more. It is only kept once a server was ready, so it is known to work.
 */
export function KnownSettings({ model, disabled }: { model: ModelEntryView | undefined; disabled: boolean }): React.JSX.Element | null {
  const profile = useServerStore((s) => s.profile)
  const applied = useServerStore((s) => s.profileApplied)
  const check = useServerStore((s) => s.sharedCheck)
  const shared = useServerStore((s) => s.shared)
  const sharedApplied = useServerStore((s) => s.sharedApplied)
  const { forgetProfile, takeShared } = useServerStore.getState()

  if (profile) {
    const took = [
      profile.actualContext !== null && `${profile.actualContext.toLocaleString()} tokens of context`,
      profile.loadMs !== null && `ready in ${(profile.loadMs / 1000).toFixed(1)} s`
    ].filter(Boolean).join(', ')
    return (
      <Row label={applied ? 'As it last started' : 'Changed since it last started'} hint={check ? comparisonLine(check.said, check.got) : ago(profile.lastUsedAt)} title={took || undefined}>
        <ShareProfile launch={profile} />
        <button type="button" disabled={disabled} title="Forgets what worked, and starts again from the usual settings" onClick={() => void forgetProfile()} className={BUTTON}>Forget</button>
      </Row>
    )
  }
  if (!model) return null
  return (
    <div className="flex flex-col gap-2 px-3.5 py-2.5">
      <MatchingProfiles model={model} picked={sharedApplied ? shared : null} onPick={takeShared} disabled={disabled} />
      {shared && <p role="status" className="text-xs text-muted">{sharedApplied ? 'From a shared profile.' : 'From a shared profile, then changed.'}</p>}
    </div>
  )
}
