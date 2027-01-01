import { useEffect, useState } from 'react'
import type { AboutView, UpdateState } from '@shared/types.js'
import { BUTTON, LINK, ROWS, Row, Section, Toggle } from './page.js'
import { useUpdate } from './UpdateBanner.js'

const REPO = 'https://github.com/giobuilds/lowerbeam'
const LINKS = [['Source', ''], ['Privacy', '/blob/main/PRIVACY.md'], ['Report an issue', '/issues/new']]

/** Which version this is, whether there is a newer one, and where to write. */
export function About(): React.JSX.Element {
  const [about, setAbout] = useState<AboutView | null>(null)
  const [update, setUpdate] = useUpdate()
  useEffect(() => void window.llama.app.about().then(setAbout), [])
  return (
    <Section title="About">
      <div className={ROWS}>
        <Row label={about?.name ?? 'Lowerbeam'} hint={about ? [`Version ${about.version}`, about.electron, about.chrome].join(' · ') : 'Version'}>
          {LINKS.map(([name, path]) => <a key={name} href={REPO + path} data-external="true" className={LINK}>{name}</a>)}
        </Row>
        <Updates state={update} onChange={setUpdate} />
      </div>
    </Section>
  )
}

/** The update setting, where things stand, and a way to check now. */
function Updates({ state, onChange }: { state: UpdateState | null; onChange: (state: UpdateState) => void }): React.JSX.Element {
  if (state?.phase === 'store') return <Row label="New versions" hint="From the Microsoft Store" />
  if (state?.phase === 'unsupported') return <Row label="New versions" hint="Not checked in a development build" />
  const on = state !== null && state.enabled !== false
  const status = !on
    ? null
    : state.phase === 'checking'
      ? 'Checking…'
      : state.phase === 'available'
        ? `${state.version} is available.`
        : state.phase === 'error'
          ? `Could not check: ${state.error}`
          : 'Up to date, as of the last check.'
  return (
    <Row label="Check GitHub for new versions" hint={status}>
      {on && state.phase === 'available' && state.url && <a href={state.url} data-external="true" className={LINK}>See the release</a>}
      {on && (state.phase === 'idle' || state.phase === 'error') && (
        <button type="button" onClick={() => void window.llama.update.check().then(onChange)} className={BUTTON}>Check now</button>
      )}
      <Toggle on={on} label="Check GitHub for new versions" disabled={!state} onChange={(next) => void window.llama.update.setEnabled(next).then(onChange)} />
    </Row>
  )
}
