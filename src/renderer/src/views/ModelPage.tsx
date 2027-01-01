import { useEffect, useState } from 'react'
import { contextAdvice, type CapabilityStatus } from '@shared/capability.js'
import { fileName } from '@shared/paths.js'
import { KV_CACHE_TYPES, type KvCacheType, type LaunchConfig, type ModelEntryView } from '@shared/types.js'
import { HealthCheck } from '../components/HealthCheck.js'
import { Icon } from '../components/Icon.js'
import { sizeOf } from '../components/InstalledModels.js'
import { KnownSettings } from '../components/KnownSettings.js'
import { MeasureForWork } from '../components/MeasureForWork.js'
import { CARD, Fold, INPUT, LINK, Page, ROWS, Row, Section, TAG, Toggle } from '../components/page.js'
import { ServerTrouble } from '../components/ServerTrouble.js'
import { Speculation } from '../components/Speculation.js'
import { SpeedComparison } from '../components/SpeedComparison.js'
import { UseModel, useServed } from '../components/UseModel.js'
import { VramBar } from '../components/VramBar.js'
import { useServerStore } from '../state/serverStore.js'

/** One model: what it is, how it starts on this computer, and how fast that is. */
export function ModelPage({ path, onBack, onLog, onFlags }: { path: string; onBack: () => void; onLog: () => void; onFlags: () => void }): React.JSX.Element {
  // A file from elsewhere is not in the list.
  const model = useServerStore((s) => s.models.find((one) => one.path === path))
  const chosen = useServerStore((s) => s.draft.modelPath === path)
  const selectModel = useServerStore((s) => s.selectModel)
  const live = useServed(path) !== null
  const file = fileName(path)
  const name = model?.name || file

  // The settings on this page are the ones the next start uses.
  useEffect(() => void selectModel(path), [path, selectModel])

  return (
    <Page title={name} from={{ name: 'Models', onOpen: onBack }}>
      <ServerTrouble onWhy={onLog} />
      <div className={CARD}>
        <div className="flex items-center gap-3 px-3.5 pb-1 pt-2.5">
          <Icon name="models" className="size-5 text-muted" />
          <div className="min-w-0 flex-1">
            <p className="truncate text-[15px] font-semibold">{name}</p>
            <p className="truncate font-mono text-xs text-muted" title={path}>{file}</p>
          </div>
          {model?.projectorPath && <span className={TAG}><Icon name="image" className="size-3.5" />Reads images</span>}
          <UseModel path={path} />
        </div>
        {model && (
          <p className="flex flex-wrap gap-x-5 px-3.5 pb-2.5 pl-11.5 text-xs text-muted">
            <span>{[model.quant, sizeOf(model.fileSize)].filter(Boolean).join(' · ')}</span>
            {model.contextLength && <span>Trained for {model.contextLength.toLocaleString()} tokens</span>}
            {model.lastUsedAt && <span>Last used {new Date(model.lastUsedAt).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' })}</span>}
          </p>
        )}
      </div>
      {chosen && (
        <>
          <Settings model={model} live={live} />
          <Advanced live={live} onFlags={onFlags} />
          <Fold title="Compare speeds">
            <SpeedComparison path={path} />
          </Fold>
          {model?.hasChatTemplate && (
            <Fold title="Work">
              <MeasureForWork path={path} />
            </Fold>
          )}
        </>
      )}
    </Page>
  )
}

const useSupports = (): ((flag: string) => boolean) => {
  const binary = useServerStore((s) => s.binary)
  return (flag) => !binary || binary.flags.includes(flag)
}

function Settings({ model, live }: { model: ModelEntryView | undefined; live: boolean }): React.JSX.Element {
  const { draft, plan, fit, fitLoading, binary, devices, setDraft } = useServerStore()
  const supports = useSupports()
  const canFit = supports('--fit')
  const noCard = Boolean(binary) && devices.length === 0
  const fitted = fitLoading ? 'Checking…' : fit
    ? [
        fit.contextSize ? `${Math.round(fit.contextSize / 1024)}k of context` : '',
        noCard || fit.gpuLayers === null ? '' : fit.gpuLayers === -1 ? 'all on the graphics card' : `${fit.gpuLayers} layers on the graphics card`
      ].filter(Boolean).join(', ')
    : null

  return (
    <Section title="Settings" aside={live && <span className="text-xs text-muted">Stop it to change them</span>}>
      <div className={ROWS}>
        <KnownSettings model={model} disabled={live} />
        {canFit && (
          <Row label="Fit to this computer" hint={draft.autoFit ? fitted : null} title={fit?.raw}>
            <Toggle on={draft.autoFit} label="Fit to this computer" disabled={live} onChange={(autoFit) => setDraft({ autoFit })} />
          </Row>
        )}
        {!(canFit && draft.autoFit) && (
          <>
            <Row label="Context" hint={<ContextAdvice path={draft.modelPath} current={draft.contextSize} disabled={live} onUse={(contextSize) => setDraft({ contextSize })} />} title="In tokens. 0 is all it was trained for.">
              <Num label="Context" value={draft.contextSize} min={0} step={512} disabled={live} onChange={(contextSize) => setDraft({ contextSize })} />
            </Row>
            <Row label="Layers on the graphics card" title="999 is all of them.">
              <Num label="Layers on the graphics card" value={draft.gpuLayers} min={0} disabled={live} onChange={(gpuLayers) => setDraft({ gpuLayers })} />
            </Row>
            {plan && !noCard && <VramBar plan={plan} />}
          </>
        )}
        <Experts model={model} live={live} />
        <Vision model={model} live={live} />
        {model && (supports('--spec-type') || supports('--model-draft')) && <Speculation model={model} disabled={live} />}
      </div>
    </Section>
  )
}

function Num({ label, value, min, max, step, disabled, onChange }: {
  label: string
  value: number
  min: number
  max?: number
  step?: number
  disabled: boolean
  onChange: (value: number) => void
}): React.JSX.Element {
  return <input aria-label={label} type="number" min={min} max={max} step={step} value={value} disabled={disabled} onChange={(e) => onChange(Number(e.target.value))} className={`${INPUT} w-28`} />
}

/**
 * What coding runs on this model have needed, from the capability record:
 * the cache is sized by the launch and nothing else, so this is the number
 * the launch has to cover, and the trained length is not it. Identifying
 * the file hashes it once; the line waits for that.
 */
function ContextAdvice({ path, current, disabled, onUse }: { path: string; current: number; disabled: boolean; onUse: (n: number) => void }): React.JSX.Element | null {
  const [status, setStatus] = useState<CapabilityStatus | null>(null)
  useEffect(() => {
    let stale = false
    setStatus(null)
    void window.llama.coding.capabilityOf(path).then((s) => {
      if (!stale) setStatus(s)
    }).catch(() => undefined)
    return () => {
      stale = true
    }
  }, [path])
  // An entry measured here was measured on a project a few hundred lines
  // long, at whatever context the launch had: it says nothing about what a
  // real project needs.
  if (!status || status.state !== 'measured' || status.record.indicative) return null
  const advice = contextAdvice(status.record)
  if (!advice || current === advice.measuredAt) return null
  return (
    <span title={`Work used up to ${advice.max.toLocaleString()} tokens in a request, over ${advice.runs} measured runs.`}>
      Work needs {advice.measuredAt.toLocaleString()}.{' '}
      <button type="button" disabled={disabled} onClick={() => onUse(advice.measuredAt)} className="text-accent hover:underline disabled:opacity-40">Use that</button>
    </span>
  )
}

/**
 * Where a mixture-of-experts model keeps its experts. Shown only for such a
 * model, and outside the manual sizing because it applies under auto-fit
 * too: --fit sizes what is left unset around it.
 */
function Experts({ model, live }: { model: ModelEntryView | undefined; live: boolean }): React.JSX.Element | null {
  const { draft, plan, setDraft } = useServerStore()
  const supports = useSupports()
  const blocks = plan?.moeBlocks ?? 0
  if (blocks === 0 || !plan || !(supports('--n-cpu-moe') || supports('--cpu-moe'))) return null
  const value = draft.cpuMoeLayers
  const mode = value === -1 ? 'all' : value > 0 ? 'some' : 'off'
  // The cache of a long context stays on the card with the attention, and can cost what this gains.
  const long = (model?.contextLength ?? 0) >= 32_768 && mode !== 'off'
  const change = (to: string): void => {
    if (to === 'off') return setDraft({ cpuMoeLayers: 0 })
    const memory: Partial<LaunchConfig> = { cpuMoeLayers: to === 'some' ? Math.max(1, Math.floor(blocks / 2)) : supports('--cpu-moe') ? -1 : blocks }
    // f16 is the untouched default. A cache someone already chose is left alone.
    if (plan.fits === false && draft.cacheTypeK === 'f16' && draft.cacheTypeV === 'f16') Object.assign(memory, { flashAttn: true, cacheTypeK: 'q8_0', cacheTypeV: 'q8_0' })
    setDraft(memory)
  }
  return (
    <Row
      label="Experts in the computer’s memory"
      hint={
        mode === 'off' ? (plan.fits === false ? <span className="text-amber-200">It is too large for the graphics card without this.</span> : 'For a model that is too large for the graphics card.')
          : `${(plan.expertsOnCpuMiB / 1024).toFixed(1)} GB of it.${long ? ' A shorter context keeps it fast.' : ''}`
      }
    >
      {mode === 'some' && <Num label="How many layers" value={value} min={1} max={blocks} disabled={live} onChange={(n) => setDraft({ cpuMoeLayers: Math.max(1, Math.min(blocks, n || 1)) })} />}
      <select aria-label="Experts in the computer’s memory" value={mode} disabled={live} onChange={(e) => change(e.target.value)} className={INPUT}>
        <option value="off">None</option>
        <option value="all">All</option>
        <option value="some">Some layers</option>
      </select>
    </Row>
  )
}

/**
 * Where the part that sees runs. Without it the model loads text-only and
 * never says so; with it on the graphics card it takes over a gigabyte the
 * model may need (#147).
 */
function Vision({ model, live }: { model: ModelEntryView | undefined; live: boolean }): React.JSX.Element | null {
  const { draft, plan, setDraft } = useServerStore()
  const why = useServerStore((s) => s.projectorChoice)
  const supports = useSupports()
  const projector = draft.mmprojPath ?? model?.projectorPath ?? null
  if (!projector) return null
  const where = !draft.mmprojPath ? 'off' : draft.mmprojOffload !== false ? 'gpu' : 'cpu'
  return (
    <Row
      label="Images"
      title={[fileName(projector), why].filter(Boolean).join('\n')}
      hint={where === 'off' ? 'It cannot see them.' : where === 'cpu' ? 'Takes a few seconds longer for each.' : plan && plan.projectorMiB > 0 ? `Uses ${Math.round(plan.projectorMiB).toLocaleString()} MiB of graphics memory.` : null}
    >
      <select
        aria-label="Images"
        value={where}
        disabled={live}
        onChange={(e) => setDraft(e.target.value === 'off' ? { mmprojPath: null } : { mmprojPath: projector, mmprojOffload: e.target.value === 'gpu' })}
        className={INPUT}
      >
        <option value="gpu">On the graphics card</option>
        {supports('--no-mmproj-offload') && <option value="cpu">On the processor</option>}
        <option value="off">Off</option>
      </select>
    </Row>
  )
}

function Advanced({ live, onFlags }: { live: boolean; onFlags: () => void }): React.JSX.Element {
  const { draft, plan, setDraft } = useServerStore()
  const running = useServerStore((s) => Boolean(s.status?.pid))
  const supports = useSupports()
  const cache = (label: string, value: KvCacheType, onChange: (type: KvCacheType) => void): React.JSX.Element => (
    <select aria-label={label} title={label} value={value} disabled={live} onChange={(e) => onChange(e.target.value as KvCacheType)} className={INPUT}>
      {KV_CACHE_TYPES.map((type) => <option key={type} value={type}>{type}</option>)}
    </select>
  )
  return (
    <Fold title="Advanced">
      <div className={ROWS}>
        {supports('--cache-type-k') && (
          <Row label="KV cache" hint={plan?.kvCacheAuto ? 'q8_0 this time: the context does not fit otherwise.' : null}>
            {cache('Cache of the keys (K)', draft.cacheTypeK, (cacheTypeK) => setDraft({ cacheTypeK }))}
            {cache('Cache of the values (V)', draft.cacheTypeV, (cacheTypeV) => setDraft({ cacheTypeV }))}
          </Row>
        )}
        <Row label="Chats at once" hint={plan && plan.slots > 1 ? `${plan.contextPerSlot.toLocaleString()} tokens each` : null} title="They share the context.">
          <Num label="Chats at once" value={draft.parallel} min={1} max={64} disabled={live} onChange={(parallel) => setDraft({ parallel })} />
        </Row>
        <Row label="Processor threads" title="-1 lets llama.cpp decide.">
          <Num label="Processor threads" value={draft.threads} min={-1} disabled={live} onChange={(threads) => setDraft({ threads })} />
        </Row>
        {supports('--flash-attn') && (
          <Row label="Flash attention">
            <Toggle on={draft.flashAttn} label="Flash attention" disabled={live} onChange={(flashAttn) => setDraft({ flashAttn })} />
          </Row>
        )}
        {supports('--no-warmup') && (
          <Row label="Skip the warm-up" title="Try this if it crashes right after loading. Some ROCm builds do.">
            <Toggle on={draft.noWarmup} label="Skip the warm-up" disabled={live} onChange={(noWarmup) => setDraft({ noWarmup })} />
          </Row>
        )}
        <Row label="Extra flags">
          <button type="button" onClick={onFlags} className={LINK}>See all</button>
          <input aria-label="Extra flags" type="text" placeholder="--mlock --no-mmap" spellCheck={false} value={draft.extraArgs} disabled={live} onChange={(e) => setDraft({ extraArgs: e.target.value })} className={`${INPUT} w-64 font-mono`} />
        </Row>
        <HealthCheck disabled={running} />
      </div>
    </Fold>
  )
}
