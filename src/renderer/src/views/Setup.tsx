import { useEffect, useRef } from 'react'
import { RUNS_ON } from '@shared/runsOn.js'
import { computerTitle, tokensASecond } from '@shared/sharedProfile.js'
import { alreadyHere, gigabytes, installedGb, starters, type Offer } from '@shared/starterModels.js'
import { MatchingProfiles } from '../components/MatchingProfiles.js'
import { NetworkBadge } from '../components/NetworkBadge.js'
import { IncludedBuild, OfficialBuild } from '../components/OfficialBuild.js'
import { SetupIcon, type SetupIconName } from '../components/SetupIcon.js'
import { useDownloadStore } from '../state/downloadStore.js'
import { subscribeToGraphics, useGraphicsStore } from '../state/graphicsStore.js'
import { useServerStore } from '../state/serverStore.js'
import { choiceOf, computerOf, jobsOf, modelsHere, pickId, pickName, STEPS, useSetupStore, type Choice, type Step } from '../state/setupStore.js'

const ART: Record<Step, SetupIconName> = { welcome: 'logo', computer: 'processor', model: 'model', test: 'download', ready: 'logo' }

const PRIMARY = 'rounded-md bg-accent px-5 py-2 text-sm font-medium text-on-accent hover:brightness-110 disabled:cursor-not-allowed disabled:opacity-40'
const PLAIN = 'rounded-md border border-edge bg-panel px-5 py-2 text-sm hover:bg-hover disabled:cursor-not-allowed disabled:opacity-40'
const CARD = 'rounded-lg border border-edge bg-panel'

/**
 * What a first start opens in place of an empty chat: what the computer has, a
 * model that suits it, and a chat that is ready to answer. Nothing is
 * downloaded until someone presses Download, and all of it can be skipped.
 */
export function Setup({ onLeave }: { onLeave: (to: 'chat' | 'coding' | 'models') => void }): React.JSX.Element {
  const step = useSetupStore((s) => s.step)
  const stage = useSetupStore((s) => s.stage)
  const error = useSetupStore((s) => s.error)
  const pick = useSetupStore((s) => s.pick)
  const go = useSetupStore((s) => s.go)
  const leave = useSetupStore((s) => s.leave)
  const hasLlama = useServerStore((s) => Boolean(s.binary?.path))
  const title = useRef<HTMLHeadingElement>(null)

  useEffect(() => subscribeToGraphics(), [])
  useEffect(() => void useGraphicsStore.getState().load(), [hasLlama])
  // A screen reader reads the new page from its title.
  useEffect(() => title.current?.focus(), [step])

  const at = STEPS.indexOf(step)
  const busy = step === 'test' && !error && stage !== 'idle' && stage !== 'passed'
  const next = step === 'computer' ? hasLlama : step === 'model' ? pick !== null : stage === 'passed'
  const end = (to: 'chat' | 'coding' | 'models'): void => {
    leave()
    onLeave(to)
  }

  return (
    <main aria-label="Setup" className="flex min-h-0 flex-1 flex-col">
      <div className="flex h-11 shrink-0 items-center justify-end gap-3 px-4">
        <NetworkBadge />
        {step !== 'ready' && (
          <button type="button" onClick={() => end('chat')} className="rounded px-2 py-1 text-xs text-muted hover:bg-hover hover:text-text">
            Skip setup
          </button>
        )}
      </div>

      <div className="flex min-h-0 flex-1 overflow-y-auto px-6">
        <div className="m-auto grid w-full max-w-[760px] items-center gap-10 py-4 md:grid-cols-[220px_1fr]">
          <div className="hidden justify-center text-accent md:flex">
            <SetupIcon name={ART[step]} className={ART[step] === 'logo' ? 'size-36 text-text' : 'size-28 [stroke-width:1.2]'} />
          </div>
          <div className="flex min-w-0 flex-col gap-4">
            <h1 ref={title} tabIndex={-1} className="text-3xl font-semibold tracking-tight outline-none">
              {TITLE[step]}
            </h1>
            {step === 'welcome' && <Welcome onStart={() => go('computer')} />}
            {step === 'computer' && <YourComputer />}
            {step === 'model' && <PickModel onMore={() => end('models')} />}
            {step === 'test' && <DownloadAndTest />}
            {step === 'ready' && <Ready onLeave={end} />}
          </div>
        </div>
      </div>

      <div className="grid shrink-0 grid-cols-3 items-center px-8 pb-6 pt-4">
        <div>
          {at > 0 && step !== 'ready' && (
            <button type="button" disabled={busy} onClick={() => go(STEPS[at - 1]!)} className={PLAIN}>
              Back
            </button>
          )}
        </div>
        <p className="flex justify-center gap-2" aria-label={`Step ${at + 1} of ${STEPS.length}`} role="img">
          {STEPS.map((one, i) => (
            <i key={one} className={`h-1.5 rounded-full ${i === at ? 'w-4.5 bg-accent' : 'w-1.5 bg-field'}`} />
          ))}
        </p>
        <div className="text-right">
          {at > 0 && step !== 'ready' && (
            <button type="button" disabled={!next || busy} onClick={() => go(STEPS[at + 1]!)} className={PRIMARY}>
              Next
            </button>
          )}
        </div>
      </div>
    </main>
  )
}

const TITLE: Record<Step, string> = {
  welcome: 'Welcome to Lowerbeam',
  computer: 'Your computer',
  model: 'Pick a model',
  test: 'Download and test',
  ready: 'You’re ready'
}

function Welcome({ onStart }: { onStart: () => void }): React.JSX.Element {
  return (
    <>
      <p className="text-sm text-muted">Chat and work with AI models that run on this computer.</p>
      <div>
        <button type="button" onClick={onStart} className={PRIMARY}>
          Get started
        </button>
      </div>
    </>
  )
}

function YourComputer(): React.JSX.Element {
  const view = useSetupStore((s) => s.view)
  const graphics = useGraphicsStore((s) => s.view)
  const { binary, bundled, devices } = useServerStore()
  const computer = computerOf(view, graphics?.shared ?? false, devices)
  const free = graphics?.shared ? 0 : Math.max(0, ...devices.map((device) => device.freeMiB))
  const names = graphics?.devices.map((device) => device.name) ?? []
  return (
    <>
      <dl className="divide-y divide-edge">
        {view?.processor && <Part icon="processor" label="Processor">{view.processor}</Part>}
        {graphics && (
          <Part icon="graphics" label="Graphics">
            {names.length === 0
              ? 'None that models can use. They run on the processor.'
              : `${names.join(', ')}${computer.cardMiB ? `, ${Math.round(computer.cardMiB / 1024)} GB` : graphics.shared ? ', part of the processor' : ''}`}
          </Part>
        )}
        {computer.ramMiB > 0 && <Part icon="memory" label="Memory">{installedGb(computer.ramMiB)}</Part>}
        {binary?.path && <Part icon="model" label="llama.cpp">{binary.path === bundled?.path ? 'Included with Lowerbeam' : binary.version}</Part>}
      </dl>
      {free > 0 && (
        <p className={`${CARD} px-4 py-3`}>
          <span className="block text-xs text-muted">Free graphics memory</span>
          <span className="text-xl font-semibold">{(free / 1024).toFixed(1)} GB</span>
        </p>
      )}
      {/* The packages have llama.cpp in them. The program alone does not. */}
      {binary && !binary.path && (
        <>
          {bundled && <IncludedBuild missing disabled={false} />}
          {!bundled?.only && <OfficialBuild prominent disabled={false} />}
        </>
      )}
    </>
  )
}

function Part({ icon, label, children }: { icon: SetupIconName; label: string; children: React.ReactNode }): React.JSX.Element {
  return (
    <div className="flex items-center gap-3 py-2.5 text-sm">
      <SetupIcon name={icon} className="size-5 shrink-0 text-muted" />
      <dt className="w-24 shrink-0 text-muted">{label}</dt>
      <dd className="min-w-0 flex-1 break-words">{children}</dd>
      <SetupIcon name="check" className="size-4 shrink-0 text-emerald-300" />
    </div>
  )
}

function PickModel({ onMore }: { onMore: () => void }): React.JSX.Element {
  const view = useSetupStore((s) => s.view)
  const pick = useSetupStore((s) => s.pick)
  const choose = useSetupStore((s) => s.choose)
  const shared = useGraphicsStore((s) => s.view?.shared ?? false)
  const { devices, models, error } = useServerStore()
  const addModelDir = useServerStore((s) => s.addModelDir)

  const computer = computerOf(view, shared, devices)
  const offers = starters(computer)
  const here = modelsHere(models, computer)
  const first = offers[0]!
  // What the graphics are can become known after this page was opened, and the offers change with it.
  const gone = pick?.kind === 'offer' && !pick.shared && !offers.some((offer) => offer.file === pick.offer.file)
  useEffect(() => {
    if (!pick || gone) choose({ kind: 'offer', offer: first })
  }, [choose, first, pick, gone])

  const row = (choice: Choice, about: string): React.JSX.Element => {
    const id = pickId(choice)
    return (
      <label key={id} className={`${CARD} flex cursor-pointer items-center gap-3 px-3.5 py-3 hover:bg-hover has-checked:border-accent has-checked:ring-1 has-checked:ring-accent`}>
        <input type="radio" name="setup-model" checked={pick !== null && pickId(pick) === id} onChange={() => choose(choice)} className="size-4 shrink-0 accent-accent" />
        <span className="min-w-0">
          <span className="block truncate text-sm font-semibold">{pickName(choice)}</span>
          <span className="block text-xs text-muted">{about}</span>
        </span>
      </label>
    )
  }

  return (
    <>
      <fieldset className="flex flex-col gap-2">
        <legend className="sr-only">Models</legend>
        {offers.map((offer) =>
          row({ kind: 'offer', offer }, `${offer.why} · ${alreadyHere(offer, models) ? 'on this computer' : sizeOf(offer)}`)
        )}
        {here.length > 0 && <p className="mt-2 text-xs text-muted">Already on this computer</p>}
        {here.map((model) => row({ kind: 'mine', model }, [model.quant, gigabytes(model.fileSize)].filter(Boolean).join(' · ')))}
      </fieldset>
      <MatchingProfiles picked={pick?.kind === 'offer' ? (pick.shared ?? null) : null} onPick={(profile) => choose(choiceOf(profile))} />
      <div className="flex flex-wrap gap-x-5 gap-y-1 text-[13px] text-accent">
        <button type="button" onClick={() => void addModelDir()} className="hover:underline">Use a folder of models…</button>
        <button type="button" onClick={onMore} className="hover:underline">Look for another one</button>
      </div>
      {error && <p role="alert" className="text-xs text-rose-300">{error}</p>}
    </>
  )
}

/** With what reads images for it, which comes with the download. */
const sizeOf = (offer: Offer): string => gigabytes(offer.bytes + offer.imageBytes)

function DownloadAndTest(): React.JSX.Element | null {
  const { pick, stage, error, speed, runsOn, run, cancel } = useSetupStore()
  const jobs = useDownloadStore((s) => s.jobs)
  const models = useServerStore((s) => s.models)
  const loading = useServerStore((s) => s.status?.loadStage)
  const serving = useServerStore((s) => Boolean(s.status?.pid))
  const testing = useGraphicsStore((s) => s.step)
  if (!pick) return null

  const offer = pick.kind === 'offer' ? pick.offer : null
  const mustFetch = offer !== null && !alreadyHere(offer, models)
  const going = offer ? jobsOf(offer, jobs).filter((job) => job.state === 'running' || job.state === 'queued' || job.state === 'done') : []
  const total = offer ? Math.max(offer.bytes + offer.imageBytes, going.reduce((sum, job) => sum + job.expectedBytes, 0)) : 0
  const pct = total ? Math.min(100, Math.floor((going.reduce((sum, job) => sum + job.receivedBytes, 0) / total) * 100)) : 0
  const failed = error !== null
  const busy = !failed && stage !== 'idle' && stage !== 'passed'

  return (
    <>
      <div className={`${CARD} flex flex-col gap-2.5 p-3.5`}>
        <div className="flex items-center gap-2.5">
          <b className="min-w-0 truncate text-sm font-semibold">{pickName(pick)}</b>
          <span className="shrink-0 text-[13px] text-muted">{offer ? (mustFetch ? sizeOf(offer) : 'on this computer') : pick.kind === 'mine' && gigabytes(pick.model.fileSize)}</span>
          <span className="flex-1" />
          {busy ? (
            <button type="button" onClick={() => void cancel()} className="shrink-0 text-[13px] text-accent hover:underline">Cancel</button>
          ) : (
            stage !== 'passed' && (
              <button type="button" onClick={() => void run()} className={`${PRIMARY} shrink-0 !px-4 !py-1.5`}>
                {failed ? 'Try again' : mustFetch ? 'Download' : 'Test'}
              </button>
            )
          )}
        </div>
        {stage === 'download' && !failed && (
          <>
            <div role="progressbar" aria-label={`Downloading ${pickName(pick)}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct} className="h-1.5 overflow-hidden rounded-full bg-edge">
              <div className="h-full bg-accent transition-all" style={{ width: `${pct}%` }} />
            </div>
            <p className="text-xs text-muted">{pct} % of {gigabytes(total)}</p>
          </>
        )}
      </div>

      <div role="status" className="flex min-h-6 items-center gap-3 text-sm">
        {busy && <span aria-hidden="true" className="size-4 shrink-0 animate-spin rounded-full border-2 border-edge border-t-accent motion-reduce:animate-none" />}
        {stage === 'passed' && <SetupIcon name="check" className="size-5 shrink-0 text-emerald-300" />}
        {!failed && (
          <span className={stage === 'passed' ? '' : 'text-muted'}>
            {stage === 'idle' && offer && mustFetch && `It comes from ${offer.repo} on Hugging Face, which sees your internet address. Then it is tested here.`}
            {stage === 'idle' && !mustFetch && 'The model is started and answers a short question.'}
            {stage === 'download' && 'Waiting for the download'}
            {stage === 'compare' && `Testing which is faster: ${RUNS_ON[testing ?? 'graphics'].toLowerCase()}. This can take a few minutes.`}
            {stage === 'start' && (loading ? `Starting the model: ${loading}` : 'Starting the model')}
            {stage === 'passed' && ['Test passed', speed && tokensASecond(speed), runsOn && RUNS_ON[runsOn].toLowerCase()].filter(Boolean).join(' · ')}
          </span>
        )}
      </div>
      {pick.kind === 'offer' && pick.shared && stage !== 'passed' && (
        <p className="text-xs text-muted">With the settings of a computer with {computerTitle(pick.shared)}. It got {tokensASecond(pick.shared.speed)}.</p>
      )}
      {stage === 'idle' && serving && <p className="text-xs text-muted">The model that is running now is stopped first.</p>}
      {failed && (
        <p role="alert" className="rounded-md border border-rose-900 bg-rose-950/40 px-3 py-2 text-[13px] text-rose-200">
          {error}
        </p>
      )}
    </>
  )
}

function Ready({ onLeave }: { onLeave: (to: 'chat' | 'coding') => void }): React.JSX.Element {
  const pick = useSetupStore((s) => s.pick)
  return (
    <>
      {pick && <p className="text-sm text-muted">{pickName(pick)} is running.</p>}
      <div className="flex flex-wrap gap-2">
        <button type="button" onClick={() => onLeave('chat')} className={PRIMARY}>Start chatting</button>
        <button type="button" onClick={() => onLeave('coding')} className={PLAIN}>Work on a project</button>
      </div>
    </>
  )
}
