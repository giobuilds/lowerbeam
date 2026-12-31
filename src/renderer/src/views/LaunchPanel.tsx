import { useEffect, useState } from 'react'
import { useServerStore } from '../state/serverStore.js'
import { canDraftFor, isAutoSpeculation } from '@shared/speculation.js'
import { contextAdvice, type CapabilityStatus } from '@shared/capability.js'
import { assignSensors } from '@shared/gpuReadout.js'
import { KV_CACHE_TYPES, type LocalApiSettings, type ServerStatus } from '@shared/types.js'
import { Field, inputClass } from '../components/Field.js'
import { GpuReadout, useGpuSensors } from '../components/GpuReadout.js'
import { GraphicsChoice } from '../components/GraphicsChoice.js'
import { StatusBadge } from '../components/StatusBadge.js'
import { ModelPicker } from '../components/ModelPicker.js'
import { VramBar } from '../components/VramBar.js'
import { HealthCheck } from '../components/HealthCheck.js'
import { ProfileBadge } from '../components/ProfileBadge.js'
import { SharedProfileNote } from '../components/SharedProfileNote.js'
import { IncludedBuild, ManagedBuildRow, OfficialBuild, OfficialUpdate } from '../components/OfficialBuild.js'
import { bundledLabel, managedLabel, showFirstRunOffer } from '@shared/llamaOffer.js'
import { fileName } from '@shared/paths.js'

/** Phases in which a new launch must not be attempted. */
const LIVE_PHASES = new Set(['starting', 'loading', 'ready', 'degraded', 'stopping'])

export function LaunchPanel({ onFlags }: { onFlags: () => void }): React.JSX.Element {
  const { status, binary, binaries, managed, bundled, devices, draft, busy, error, plan, fit, fitLoading, models } =
    useServerStore()
  const adoptBinaries = useServerStore((s) => s.adoptBinaries)
  const setDraft = useServerStore((s) => s.setDraft)
  const start = useServerStore((s) => s.start)
  const stop = useServerStore((s) => s.stop)
  const refreshDevices = useServerStore((s) => s.refreshDevices)
  const selectBinary = useServerStore((s) => s.selectBinary)
  const clearError = useServerStore((s) => s.clearError)
  const launchMode = useServerStore((s) => s.launchMode)
  const sensors = useGpuSensors()
  const readout = assignSensors(devices, sensors)

  const phase = status?.phase ?? 'stopped'
  const live = LIVE_PHASES.has(phase)
  const supports = (flag: string): boolean => !binary || binary.flags.includes(flag)
  const moeBlocks = plan?.moeBlocks ?? 0

  return (
    <aside className="flex w-[380px] shrink-0 flex-col gap-4 overflow-y-auto border-r border-edge bg-column p-4">
      <header className="flex items-center justify-between">
        <h1 className="text-sm font-semibold tracking-wide">Server</h1>
        <StatusBadge phase={phase} />
      </header>

      {binary &&
        showFirstRunOffer(binary.path) &&
        (bundled ? <IncludedBuild missing disabled={live} /> : null)}
      {binary && showFirstRunOffer(binary.path) && !bundled?.only && <OfficialBuild prominent disabled={live} />}

      {status?.adopted && phase === 'ready' && (
        <p className="rounded-md border border-sky-800 bg-sky-950/40 p-2.5 text-xs text-sky-200">
          Attached to a llama-server that was already running (pid {status.pid}).
        </p>
      )}

      {error && (
        <p role="alert"
          className="cursor-pointer rounded-md border border-rose-800 bg-rose-950/50 p-2.5 text-xs text-rose-200"
          onClick={clearError}
        >
          {error} <button type="button" className="font-medium underline-offset-2 hover:underline">Dismiss</button>
        </p>
      )}

      {status?.error && phase === 'crashed' && (
        <p role="alert" className="rounded-md border border-rose-800 bg-rose-950/50 p-2.5 text-xs text-rose-200">
          {status.error}
        </p>
      )}

      {phase === 'ready' && <NextQuantNote />}

      <LaunchModeToggle disabled={live} />

      {launchMode === 'single' ? (
        <>
      <ModelPicker disabled={live} />

      <ProfileBadge disabled={live} />
      <SharedProfileNote disabled={live} />

      {draft.mmprojPath && <ProjectorPlacement disabled={live} projectorMiB={plan?.projectorMiB ?? 0} />}

      {supports('--fit') && (
        <section className="rounded-md border border-edge bg-ink/60 p-3">
          <label className="flex items-start gap-2">
            <input
              type="checkbox"
              className="mt-0.5"
              checked={draft.autoFit}
              disabled={live}
              onChange={(e) => setDraft({ autoFit: e.target.checked })}
            />
            <span>
              <span className="text-xs font-medium text-slate-200">
                Let llama.cpp size this launch
              </span>
              <span className="mt-0.5 block text-[11px] leading-snug text-muted">
                Context and GPU layers are left unset so llama.cpp fits them to your
                device. It knows its own allocator better than any estimate — turn
                this off to set them yourself.
              </span>
            </span>
          </label>

          {draft.autoFit && (
            <p className="mt-2 border-t border-edge pt-2 text-[11px] text-muted">
              {binary && devices.length === 0 ? (
                'Without a GPU the model runs from system memory. If that is short, it starts with fewer concurrent chats and a shorter context.'
              ) : fitLoading ? (
                'Asking llama.cpp what fits…'
              ) : fit ? (
                <>
                  It suggests <code className="text-slate-200">{fit.raw}</code>
                  {fit.contextSize ? ` (${(fit.contextSize / 1024).toFixed(0)}k context` : ''}
                  {fit.gpuLayers === -1 ? ', all layers on GPU)' : fit.gpuLayers !== null ? `, ${fit.gpuLayers} layers)` : ')'}
                </>
              ) : !draft.modelPath ? (
                // Before a model is chosen there is nothing to suggest, which is
                // different from having asked and received no answer.
                'Choose a model to see what llama.cpp would pick.'
              ) : (
                'No suggestion available for this model.'
              )}
            </p>
          )}
          {draft.autoFit && plan?.kvCacheAuto && (
            <p className="mt-2 text-[11px] text-sky-200">
              KV cache will use q8_0 for K and V so the trained context can fit.
              f16 stays the default when it fits; pick a cache type yourself to override.
            </p>
          )}
        </section>
      )}

      {plan && !draft.autoFit && !(binary && devices.length === 0) && <VramBar plan={plan} />}

      <HealthCheck disabled={live} />

      {moeBlocks > 0 && plan && (supports('--n-cpu-moe') || supports('--cpu-moe')) && (
        <ExpertOffload
          blocks={moeBlocks}
          value={draft.cpuMoeLayers}
          onCpuMiB={plan.expertsOnCpuMiB}
          fits={plan.fits}
          trainedContext={models.find((m) => m.path === draft.modelPath)?.contextLength ?? 0}
          disabled={live}
          onChange={(cpuMoeLayers) => setDraft({ cpuMoeLayers })}
          onUseHybrid={() =>
            setDraft({
              cpuMoeLayers: supports('--cpu-moe') ? -1 : moeBlocks,
              flashAttn: true,
              // f16 is the untouched default. A cache someone already chose is left alone.
              ...(draft.cacheTypeK === 'f16' && draft.cacheTypeV === 'f16'
                ? { cacheTypeK: 'q8_0' as const, cacheTypeV: 'q8_0' as const }
                : {})
            })
          }
        />
      )}

      {(supports('--spec-type') || supports('--model-draft')) && draft.modelPath && <Speculation disabled={live} speculationMiB={plan?.speculationMiB ?? 0} />}

      <div className={`grid grid-cols-2 gap-3 ${draft.autoFit ? 'opacity-50' : ''}`}>
        <Field label="GPU layers (-ngl)" hint="999 offloads everything that fits">
          <input
            type="number"
            min={0}
            className={inputClass}
            value={draft.gpuLayers}
            disabled={live || draft.autoFit}
            onChange={(e) => setDraft({ gpuLayers: Number(e.target.value) })}
          />
        </Field>
        <Field label="Context (-c)" hint="0 = the model's trained size">
          <input
            type="number"
            min={0}
            step={512}
            className={inputClass}
            value={draft.contextSize}
            disabled={live || draft.autoFit}
            onChange={(e) => setDraft({ contextSize: Number(e.target.value) })}
          />
          <ContextAdvice modelPath={draft.modelPath} current={draft.contextSize} disabled={live || draft.autoFit} onUse={(n) => setDraft({ contextSize: n })} />
        </Field>
        {supports('--cache-type-k') && (
          <Field label="KV cache K (-ctk)">
            <select
              className={inputClass}
              value={draft.cacheTypeK}
              disabled={live}
              onChange={(e) => setDraft({ cacheTypeK: e.target.value as typeof draft.cacheTypeK })}
            >
              {KV_CACHE_TYPES.map((t) => (
                <option key={t} value={t}>
                  {t}
                </option>
              ))}
            </select>
          </Field>
        )}
        {supports('--cache-type-v') && (
          <Field label="KV cache V (-ctv)">
            <select
              className={inputClass}
              value={draft.cacheTypeV}
              disabled={live}
              onChange={(e) => setDraft({ cacheTypeV: e.target.value as typeof draft.cacheTypeV })}
            >
              {KV_CACHE_TYPES.map((t) => (
                <option key={t} value={t}>
                  {t}
                </option>
              ))}
            </select>
          </Field>
        )}
        {plan?.kvCacheAuto && (
          <p className="col-span-2 text-[11px] leading-snug text-sky-200">
            This launch will use q8_0 for both K and V. f16 would not fit the wanted
            context; q8_0 keeps the same quality at about half the KV memory. Change
            either cache type to override.
          </p>
        )}
        <Field
          label="Concurrent chats (-np)"
          hint={
            plan && plan.slots > 1
              ? `${plan.contextPerSlot.toLocaleString()} tokens each`
              : 'Context is split across these'
          }
        >
          <input
            type="number"
            min={1}
            max={64}
            className={inputClass}
            value={draft.parallel}
            disabled={live}
            onChange={(e) => setDraft({ parallel: Number(e.target.value) })}
          />
        </Field>
        <Field label="Threads (-t)" hint="-1 lets llama.cpp decide">
          <input
            type="number"
            min={-1}
            className={inputClass}
            value={draft.threads}
            disabled={live}
            onChange={(e) => setDraft({ threads: Number(e.target.value) })}
          />
        </Field>
      </div>

      <div className="flex flex-col gap-2">
        {supports('--flash-attn') && (
          <label className="flex items-center gap-2 text-xs text-slate-300">
            <input
              type="checkbox"
              checked={draft.flashAttn}
              disabled={live}
              onChange={(e) => setDraft({ flashAttn: e.target.checked })}
            />
            Flash attention (-fa)
          </label>
        )}
        {supports('--no-warmup') && (
          <label
            className="flex items-center gap-2 text-xs text-slate-300"
            title="Some ROCm builds segfault during the warmup run. Enable this if launching crashes immediately after loading."
          >
            <input
              type="checkbox"
              checked={draft.noWarmup}
              disabled={live}
              onChange={(e) => setDraft({ noWarmup: e.target.checked })}
            />
            Skip warmup (--no-warmup)
          </label>
        )}
      </div>

      <Field label="Extra flags">
        <input
          type="text"
          className={inputClass}
          placeholder="--mlock --no-mmap"
          value={draft.extraArgs}
          disabled={live}
          onChange={(e) => setDraft({ extraArgs: e.target.value })}
        />
      </Field>
      <button type="button" onClick={onFlags} className="-mt-2 self-start text-[11px] text-accent hover:underline">
        See every flag
      </button>
        </>
      ) : (
        <RouterSetup disabled={live} />
      )}

      <div className="flex gap-2">
        <button
          type="button"
          onClick={() => void start()}
          disabled={live || busy || !binary?.path}
          className="flex-1 rounded-md bg-accent px-3 py-2 text-sm font-medium text-ink
                     hover:brightness-110 disabled:cursor-not-allowed disabled:opacity-40"
        >
          Launch
        </button>
        <button
          type="button"
          onClick={() => void stop()}
          disabled={!live || busy}
          className="flex-1 rounded-md border border-edge px-3 py-2 text-sm font-medium
                     hover:border-rose-500 hover:text-rose-200 disabled:opacity-40"
        >
          Stop
        </button>
      </div>

      <LocalApi status={status} />

      <section className="mt-2 border-t border-edge pt-3">
        <div className="flex items-center justify-between">
          <h2 className="text-xs font-semibold text-muted">Devices</h2>
          <button
            type="button"
            onClick={() => void refreshDevices()}
            className="text-[11px] text-muted hover:text-accent"
          >
            Refresh
          </button>
        </div>
        {devices.length === 0 ? (
          <p className="mt-1 text-[11px] text-muted">CPU only — no GPU devices reported.</p>
        ) : (
          devices.map((d, i) => {
            const sensor = readout[i]
            return (
              <div key={d.id} className="mt-2">
                <div className="flex justify-between text-[11px]">
                  <span className="text-slate-300">
                    {d.id} · {d.name}
                  </span>
                  <span className="text-muted">
                    {(d.totalMiB - d.freeMiB).toLocaleString()} / {d.totalMiB.toLocaleString()} MiB
                  </span>
                </div>
                <div className="mt-1 h-1.5 overflow-hidden rounded-full bg-ink">
                  <div
                    className="h-full bg-accent"
                    style={{
                      width: `${Math.min(100, ((d.totalMiB - d.freeMiB) / d.totalMiB) * 100)}%`
                    }}
                  />
                </div>
                {sensor && <GpuReadout sensor={sensor} />}
              </div>
            )
          })
        )}
        <GraphicsChoice disabled={live} />
      </section>

      {binary &&
        !showFirstRunOffer(binary.path) &&
        (bundled?.only ? <IncludedBuild missing={false} disabled={live} /> : <OfficialBuild disabled={live} />)}

      {binary && binary.path !== '' && (
        <footer className="mt-auto pt-3 text-[11px] leading-relaxed text-muted">
          {binaries.length > 1 ? (
            <Field
              label="llama.cpp binary"
              hint="More than one install found — the newest is preferred, but you choose."
            >
              <select
                className={inputClass}
                value={binary.path}
                disabled={live}
                onChange={(e) => void selectBinary(e.target.value)}
              >
                {binaries.map((b) => (
                  <option key={b.path} value={b.path}>
                    {b.path === bundled?.path
                      ? bundledLabel(b.version)
                      : managed && b.path === managed.path
                        ? managedLabel(b.version, b.kind, managed.backend)
                        : `${b.label} — ${b.path}`}
                  </option>
                ))}
              </select>
            </Field>
          ) : managed?.path === binary.path || bundled?.path === binary.path ? null : (
            <div className="truncate" title={binary.path}>
              {binary.path}
            </div>
          )}
          <div className="mt-1">
            {binary.path === bundled?.path
              ? bundledLabel(binary.version)
              : managed && managed.path === binary.path
                ? managedLabel(binary.version, binary.kind, managed.backend)
                : `${binary.kind === 'unified' ? 'llama serve' : 'llama-server'} · build ${binary.version}`}
          </div>
          {managed && (
            <ManagedBuildRow
              path={managed.path}
              disabled={live}
              onRemoved={(selection) => adoptBinaries(selection)}
            />
          )}
          <OfficialUpdate disabled={live} />
          {status?.port && (
            <a
              href={`http://127.0.0.1:${status.port}`}
              target="_blank"
              rel="noreferrer"
              className="text-accent hover:underline"
            >
              open built-in web UI :{status.port}
            </a>
          )}
        </footer>
      )}
    </aside>
  )
}

/**
 * What coding runs on this model have needed, from the capability record:
 * the cache is sized by the launch and nothing else, so this is the number
 * the launch has to cover, and the trained length is not it. Identifying
 * the file hashes it once; the line waits for that.
 */
function ContextAdvice({ modelPath, current, disabled, onUse }: { modelPath: string; current: number; disabled: boolean; onUse: (n: number) => void }): React.JSX.Element | null {
  const [status, setStatus] = useState<CapabilityStatus | null>(null)
  useEffect(() => {
    let stale = false
    setStatus(null)
    if (!modelPath) return
    void window.llama.coding.capabilityOf(modelPath).then((s) => {
      if (!stale) setStatus(s)
    }).catch(() => undefined)
    return () => {
      stale = true
    }
  }, [modelPath])
  // An entry measured here was measured on a project a few hundred lines
  // long, at whatever context the launch had: it says nothing about what a
  // real project needs.
  if (!modelPath || !status || status.state !== 'measured' || status.record.indicative) return null
  const advice = contextAdvice(status.record)
  // Nothing to say when the launch already matches; one short line otherwise,
  // with the measurement behind it in the tooltip.
  if (!advice || current === advice.measuredAt) return null
  const detail = `Work runs on this model reached up to ${advice.max.toLocaleString()} tokens in a request, ${advice.needed.toLocaleString()} for nine in ten, over ${advice.runs} measured runs; the record was measured at ${advice.measuredAt.toLocaleString()}.`
  return (
    <p className="mt-1 text-[11px] leading-snug text-muted" title={detail}>
      {current === 0 ? <span className="text-amber-200">0 is the trained length. </span> : null}
      Work runs need {advice.measuredAt.toLocaleString()}.{' '}
      <button type="button" disabled={disabled} onClick={() => onUse(advice.measuredAt)} className="text-accent hover:underline disabled:opacity-50">
        Use it
      </button>
    </p>
  )
}

/**
 * Where a mixture-of-experts model keeps its experts. Shown only for such a
 * model, and outside the manual-sizing grid because it applies under auto-fit
 * too: --fit sizes what is left unset around it.
 */
function ExpertOffload({
  blocks,
  value,
  onCpuMiB,
  fits,
  trainedContext,
  disabled,
  onChange,
  onUseHybrid
}: {
  blocks: number
  value: number
  onCpuMiB: number
  fits: boolean | null
  trainedContext: number
  disabled: boolean
  onChange: (cpuMoeLayers: number) => void
  onUseHybrid: () => void
}): React.JSX.Element {
  const mode = value === -1 ? 'all' : value > 0 ? 'some' : 'off'
  const hint =
    mode === 'off'
      ? 'Experts stay with their layers. Move them to system RAM when the model is too large for VRAM.'
      : `${Math.round(onCpuMiB).toLocaleString()} MiB of experts in system RAM; attention stays on the GPU.`
  const longContext = trainedContext >= 32_768 && (mode !== 'off' || fits === false)
  return (
    <div className="space-y-1.5">
      <Field label="MoE experts in system RAM (--cpu-moe)" hint={hint}>
        <div className="flex gap-2">
          <select
            className={inputClass}
            value={mode}
            disabled={disabled}
            onChange={(e) => onChange(e.target.value === 'all' ? -1 : e.target.value === 'some' ? Math.max(1, Math.floor(blocks / 2)) : 0)}
          >
            <option value="off">Off</option>
            <option value="all">All {blocks} layers</option>
            <option value="some">The first N layers</option>
          </select>
          {mode === 'some' && (
            <input
              aria-label="Layers whose experts go to system RAM"
              type="number"
              min={1}
              max={blocks}
              className={inputClass}
              value={value}
              disabled={disabled}
              onChange={(e) => onChange(Math.max(1, Math.min(blocks, Number(e.target.value) || 1)))}
            />
          )}
        </div>
      </Field>
      {mode === 'off' && fits === false && (
        <button
          type="button"
          disabled={disabled}
          onClick={onUseHybrid}
          title="Sets --cpu-moe so every layer’s experts stay in system RAM. If the KV cache is still f16, switches it to q8_0 and turns flash attention on."
          className="rounded border border-sky-800 bg-sky-950/40 px-2 py-1 text-[11px] text-sky-100 hover:border-sky-500 disabled:opacity-50"
        >
          Use hybrid offload
        </button>
      )}
      {longContext && (
        <p className="text-[11px] leading-snug text-amber-200/90">
          Trained for {trainedContext.toLocaleString()} tokens. That KV cache stays on the GPU with the attention and can erase the speed from keeping experts in system RAM, especially when system RAM is tight. A shorter context, or q8_0 KV, keeps it.
        </p>
      )}
    </div>
  )
}

/**
 * The server as an API for other programs: a port that stays the same across
 * launches, a key, and the local network only with that key. Settings apply
 * from the next launch; while a server runs, its URLs and key can be copied.
 */
function LocalApi({ status }: { status: ServerStatus | null }): React.JSX.Element | null {
  const [api, setApi] = useState<LocalApiSettings | null>(null)
  const [portText, setPortText] = useState('')
  const [showKey, setShowKey] = useState(false)
  const [lanIps, setLanIps] = useState<string[]>([])
  const [problem, setProblem] = useState('')
  const [copied, setCopied] = useState<string | null>(null)

  useEffect(() => {
    void window.llama.localApi.get().then((a) => {
      setApi(a)
      setPortText(a.port ? String(a.port) : '')
    })
    void window.llama.localApi.lanAddresses().then(setLanIps)
  }, [])
  if (!api) return null

  const save = async (patch: Partial<LocalApiSettings>): Promise<void> => {
    try {
      setApi(await window.llama.localApi.set({ ...api, ...patch }))
      setProblem('')
    } catch (err) {
      setProblem((err as Error).message)
    }
  }
  const commitPort = (): void => {
    const text = portText.trim()
    if (!text) return void save({ port: null })
    const n = Number(text)
    if (!Number.isInteger(n) || n < 1024 || n > 65535) return setProblem('A port between 1024 and 65535, or empty for a free one each launch.')
    void save({ port: n })
  }
  const generate = (): void => {
    const bytes = crypto.getRandomValues(new Uint8Array(24))
    void save({ apiKey: Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('') })
  }
  const copy = (label: string, text: string): void => {
    void navigator.clipboard.writeText(text).then(() => {
      setCopied(label)
      setTimeout(() => setCopied(null), 1500)
    })
  }

  const running = status?.phase === 'ready' && status.port ? status : null
  const urls = running ? [`http://127.0.0.1:${running.port}/v1`, ...(running.lan ? lanIps.map((ip) => `http://${ip}:${running.port}/v1`) : [])] : []
  // With no port and no key set, the running server's key was made at launch.
  const keyChanged = api.apiKey ? api.apiKey !== running?.apiKey : api.port !== null && !!running?.apiKey
  const pending = running && ((api.port !== null && api.port !== running.port) || keyChanged || api.lan !== running.lan)

  return (
    <section className="mt-2 space-y-2 border-t border-edge pt-3">
      <h2 className="text-xs font-semibold text-muted">Local API</h2>
      <p className="text-[11px] leading-snug text-muted">
        Lets other programs — an editor, an agent, a script — use the model this app runs, through its OpenAI-compatible
        API. Settings apply from the next launch.
      </p>
      <div className="grid grid-cols-2 gap-3">
        <Field label="Port" hint="Empty: a free port each launch">
          <input
            type="number"
            min={1024}
            max={65535}
            placeholder="automatic"
            className={inputClass}
            value={portText}
            onChange={(e) => setPortText(e.target.value)}
            onBlur={commitPort}
            onKeyDown={(e) => e.key === 'Enter' && commitPort()}
          />
        </Field>
        <Field label="API key" hint={api.apiKey ? 'Required by every client, this app included' : api.port === null ? 'Empty: a new key each launch' : 'None: anyone on this computer can use it'}>
          <div className="flex gap-1">
            <input
              type={showKey ? 'text' : 'password'}
              className={`${inputClass} min-w-0 font-mono text-xs`}
              value={api.apiKey}
              placeholder={api.port === null ? 'automatic' : 'none'}
              spellCheck={false}
              onChange={(e) => setApi({ ...api, apiKey: e.target.value })}
              onBlur={() => void save({ apiKey: api.apiKey.trim(), lan: api.apiKey.trim() ? api.lan : false })}
            />
          </div>
          <span className="mt-1 flex gap-2 text-[11px]">
            <button type="button" onClick={generate} className="text-accent hover:underline">Generate</button>
            {api.apiKey && (
              <>
                <button type="button" onClick={() => setShowKey(!showKey)} className="text-muted hover:text-slate-200">{showKey ? 'Hide' : 'Show'}</button>
                <button type="button" onClick={() => void save({ apiKey: '', lan: false })} className="text-muted hover:text-rose-300">Clear</button>
              </>
            )}
          </span>
        </Field>
      </div>
      <label className={`flex items-center gap-2 text-[11px] ${api.apiKey ? 'text-slate-200' : 'text-muted'}`}>
        <input type="checkbox" checked={api.lan} disabled={!api.apiKey} onChange={(e) => void save({ lan: e.target.checked })} />
        Also listen on the local network
        <span className="text-muted">{api.apiKey ? '(other machines need the key)' : '(needs an API key)'}</span>
      </label>
      {problem && <p className="text-[11px] text-rose-300">{problem}</p>}
      {running && (
        <div className="space-y-1 rounded border border-edge bg-ink/60 p-2 text-[11px]">
          {urls.map((u) => (
            <div key={u} className="flex items-center gap-2">
              <code className="min-w-0 flex-1 truncate text-slate-200">{u}</code>
              <button type="button" onClick={() => copy(u, u)} className="text-accent hover:underline">{copied === u ? 'Copied' : 'Copy'}</button>
            </div>
          ))}
          {running.apiKey && (
            <div className="flex items-center gap-2">
              <span className="flex-1 text-muted">API key</span>
              <button type="button" onClick={() => copy('key', running.apiKey!)} className="text-accent hover:underline">{copied === 'key' ? 'Copied' : 'Copy key'}</button>
            </div>
          )}
          {running.router && (
            <p className="text-muted">
              Clients name the model in each request — <code className="text-slate-300">"model": "{running.router.models[0]?.id}"</code> — from:{' '}
              {running.router.models.map((m) => m.id).join(', ')}. GET <code>/v1/models</code> lists them.
            </p>
          )}
          {pending && <p className="text-amber-200/80">The running server was launched with different settings; they apply from the next launch.</p>}
        </div>
      )}
    </section>
  )
}

/** One model per launch, or several behind llama-server's router. */
function LaunchModeToggle({ disabled }: { disabled: boolean }): React.JSX.Element {
  const mode = useServerStore((s) => s.launchMode)
  const setMode = useServerStore((s) => s.setLaunchMode)
  const option = (value: 'single' | 'router', label: string, why: string): React.JSX.Element => (
    <button
      type="button"
      disabled={disabled}
      title={why}
      onClick={() => setMode(value)}
      aria-pressed={mode === value}
      className={`flex-1 rounded px-2 py-1 text-[11px] ${mode === value ? 'bg-ink text-slate-100' : 'text-muted hover:text-slate-200'} disabled:opacity-50`}
    >
      {label}
    </button>
  )
  return (
    <div role="group" aria-label="Launch mode" className="flex gap-1 rounded border border-edge p-0.5">
      {option('single', 'One model', 'Launch one model with the settings below.')}
      {option('router', 'Several models', 'One server that loads each chosen model when a request names it, with that model’s own saved settings.')}
    </div>
  )
}

/**
 * Router mode: which models the server may load, and how many at once.
 * Each runs with the settings it last launched with on its own (its
 * profile), or the defaults; the plan is the worst case of the largest
 * ones resident together, each in its own process.
 */
function RouterSetup({ disabled }: { disabled: boolean }): React.JSX.Element {
  const models = useServerStore((s) => s.models)
  const chosen = useServerStore((s) => s.routerDraft)
  const plan = useServerStore((s) => s.routerPlan)
  const toggle = useServerStore((s) => s.toggleRouterModel)
  const toggleEmbed = useServerStore((s) => s.toggleEmbed)
  const setMax = useServerStore((s) => s.setRouterMax)
  const usable = models.filter((m) => !m.error && !m.isProjector)
  const mib = (n: number): string => `${(n / 1024).toFixed(1)} GiB`
  return (
    <section className="space-y-2 rounded-md border border-edge bg-ink/60 p-3">
      <p className="text-[11px] leading-snug text-muted">
        Requests name the model they want; one that is not loaded is loaded then, with the settings it last ran with here. Past the limit, the least recently
        used model is unloaded to make room. Mark a chosen model for CPU embeddings to serve them to other programs through
        this server; Lowerbeam does not use them itself. That model is not offered for chat. Raise “loaded at once” if it should stay loaded beside the
        model that chats.
      </p>
      <div className="max-h-56 space-y-1 overflow-y-auto">
        {usable.map((m) => {
          const planned = plan?.models.find((p) => p.modelPath === m.path)
          return (
            <div key={m.path}>
              <label className="flex items-baseline gap-2 text-[11px]" title={m.path}>
                <input type="checkbox" disabled={disabled} checked={chosen.models.includes(m.path)} onChange={() => toggle(m.path)} />
                <span className="min-w-0 flex-1 truncate text-slate-200">{fileName(m.path)}</span>
                {planned && (
                  <span className="shrink-0 text-muted">
                    {planned.error ? planned.error : chosen.embed.includes(m.path) ? 'CPU' : mib(planned.totalMiB)}
                  </span>
                )}
              </label>
              {chosen.models.includes(m.path) && (
                <label className="ml-5 flex items-baseline gap-2 text-[11px] text-muted" title="On the CPU. Not offered for chat. Uses no GPU memory.">
                  <input type="checkbox" disabled={disabled} checked={chosen.embed.includes(m.path)} onChange={() => toggleEmbed(m.path)} />
                  CPU embeddings
                </label>
              )}
            </div>
          )
        })}
        {usable.length === 0 && <p className="text-[11px] text-muted">No models found. Add a folder or download one first.</p>}
      </div>
      <Field label="Loaded at once (--models-max)" hint="Each loaded model is its own process with its own VRAM">
        <input
          type="number"
          min={1}
          max={Math.max(1, chosen.models.length)}
          className={inputClass}
          value={chosen.modelsMax}
          disabled={disabled || chosen.models.length === 0}
          onChange={(e) => setMax(Number(e.target.value))}
        />
      </Field>
      {plan && (
        <p className={`text-[11px] ${plan.fits === false ? 'text-rose-300' : 'text-muted'}`}>
          At most {plan.worstCase.length} loaded together: {mib(plan.worstCaseMiB)}
          {plan.freeMiB !== null ? ` of ${mib(plan.freeMiB)} free` : ''} ({plan.worstCase.join(', ')})
          {plan.fits === false ? ' — that does not fit; load fewer at once, or lower their context.' : plan.fits ? ' — fits.' : '.'}
        </p>
      )}
    </section>
  )
}

/**
 * Speculative decoding: guess a few tokens cheaply and let the model check
 * them in one pass. Offered as what this model and binary can do, with its
 * VRAM from the plan and its gain measured here rather than assumed.
 */
function Speculation({ disabled, speculationMiB }: { disabled: boolean; speculationMiB: number }): React.JSX.Element {
  const draft = useServerStore((s) => s.draft)
  const models = useServerStore((s) => s.models)
  const binary = useServerStore((s) => s.binary)
  const setDraft = useServerStore((s) => s.setDraft)
  const measure = useServerStore((s) => s.speculation)
  const runMeasure = useServerStore((s) => s.measureSpeculation)
  const status = useServerStore((s) => s.status)
  const model = models.find((m) => m.path === draft.modelPath)
  const typed = !binary || binary.flags.includes('--spec-type')
  const hasMtp = (model?.nextnLayers ?? 0) > 0
  const mode = draft.speculative ?? 'auto'
  const drafts = model
    ? models.filter((m) => m.path !== model.path && !m.error && !m.isProjector && m.fileSize < model.fileSize && canDraftFor(m, model) === null)
    : []
  const result = measure.result && measure.result.modelPath === draft.modelPath && measure.result.mode === mode ? measure.result : null
  const canMeasure = !isAutoSpeculation(mode) && mode !== 'off'
  const serverRunning = Boolean(status?.pid)
  const pct = (a: number, b: number): string => (b > 0 ? `${Math.round((a / b) * 100)}%` : '—')
  const gain = (a: number, b: number): string => (b > 0 ? `${a >= b ? '+' : ''}${Math.round(((a - b) / b) * 100)}%` : '')

  return (
    <section className="rounded-md border border-edge bg-ink/60 p-3 text-[11px]">
      <div className="flex items-center gap-2">
        <span className="text-xs font-medium text-slate-200">Speculative decoding</span>
        <select
          aria-label="Speculative decoding"
          value={mode}
          disabled={disabled}
          onChange={(e) => setDraft({ speculative: e.target.value as typeof mode })}
          className="ml-auto min-w-0 rounded border border-edge bg-ink px-1.5 py-0.5 text-[11px]"
        >
          <option value="auto">Auto (coding edits on, chat off)</option>
          <option value="off">Off</option>
          {typed && hasMtp && <option value="mtp">The model’s own MTP head</option>}
          {typed && <option value="ngram">N-gram lookup (~16 MiB)</option>}
          <option value="draft" disabled={drafts.length === 0}>
            A draft model{drafts.length === 0 ? ' (none with this tokenizer)' : ''}
          </option>
        </select>
      </div>
      <p className="mt-1 leading-snug text-muted">
        {isAutoSpeculation(mode)
          ? 'Auto turns on n-gram lookup for coding edits, where the reply copies the prompt, and leaves speculation off for prose chat unless a measurement showed it did not slow the story. It stays off if that would shrink the fitted context below 16,384 tokens.'
          : mode === 'off'
          ? hasMtp
            ? 'This model carries a multi-token-prediction head: it can draft for itself, at no cost in quality.'
            : 'Guess a few tokens cheaply and let the model check them in one pass: faster where the text is predictable, the same output.'
          : mode === 'mtp'
            ? 'The model drafts with its own MTP head. Most effective where the reply repeats what it read, as when rewriting code.'
            : mode === 'ngram'
              ? 'Drafts from repeats in the text so far. About 16 MiB; helps only when the reply copies long runs of the prompt.'
              : 'A smaller model with the same tokenizer drafts, and this one checks.'}
        {!isAutoSpeculation(mode) && mode !== 'off' && speculationMiB > 0 && <> Adds ~{Math.round(speculationMiB)} MiB to the plan above.</>}
      </p>
      {mode === 'draft' && (
        <select
          aria-label="Draft model"
          value={draft.draftModelPath ?? ''}
          disabled={disabled}
          onChange={(e) => setDraft({ draftModelPath: e.target.value || null })}
          className="mt-1 w-full rounded border border-edge bg-ink px-1.5 py-0.5 text-[11px]"
        >
          <option value="">Choose a draft model…</option>
          {drafts.map((m) => (
            <option key={m.path} value={m.path}>
              {m.fileName}
            </option>
          ))}
        </select>
      )}
      {canMeasure && (
        <div className="mt-1.5 space-y-0.5">
          <button
            type="button"
            disabled={disabled || serverRunning || measure.running || (mode === 'draft' && !draft.draftModelPath)}
            onClick={() => void runMeasure()}
            title={serverRunning ? 'Stop the server first: this launches the model twice on its own.' : 'Launch with and without it, and time a code rewrite and a short story on each.'}
            className="rounded border border-edge px-1.5 py-0.5 text-slate-200 hover:border-accent disabled:opacity-50"
          >
            {measure.running ? `Measuring: ${measure.step ?? '…'}` : 'Measure the gain'}
          </button>
          {result && (
            <p className="text-slate-300">
              Code rewrite {result.without.code.toFixed(1)} → {result.with.code.toFixed(1)} tok/s ({gain(result.with.code, result.without.code)})
              {result.with.codeDrafted > 0 && (
                <span className="text-muted">, {pct(result.with.codeAccepted, result.with.codeDrafted)} of its drafts accepted</span>
              )}
              , prose {result.without.prose.toFixed(1)} → {result.with.prose.toFixed(1)} tok/s ({gain(result.with.prose, result.without.prose)})
              {result.with.proseDrafted > 0 && (
                <span className="text-muted">, {pct(result.with.proseAccepted, result.with.proseDrafted)} of its drafts accepted</span>
              )}
              . Fitted context {result.without.context.toLocaleString()} and {result.with.context.toLocaleString()}.
            </p>
          )}
          {measure.error && <p className="text-rose-300">{measure.error}</p>}
        </div>
      )}
    </section>
  )
}


/**
 * The vision projector found beside the model, and where it runs. Without it
 * the model loads text-only and never says so; with it on the GPU it takes
 * over a gigabyte the model may need (#147). Each choice says what it costs.
 */
function ProjectorPlacement({ disabled, projectorMiB }: { disabled: boolean; projectorMiB: number }): React.JSX.Element | null {
  const draft = useServerStore((s) => s.draft)
  const setDraft = useServerStore((s) => s.setDraft)
  const why = useServerStore((s) => s.projectorChoice)
  const supports = useServerStore((s) => !s.binary || s.binary.flags.includes('--no-mmproj-offload'))
  if (!draft.mmprojPath) return null
  const onGpu = draft.mmprojOffload !== false
  return (
    <div className="rounded-md border border-violet-900/70 bg-violet-950/20 p-2.5">
      <div className="flex items-baseline justify-between gap-2">
        <span className="text-[11px] font-medium text-violet-200">Vision projector found</span>
        <select
          aria-label="Vision projector"
          value={onGpu ? 'gpu' : 'cpu'}
          disabled={disabled}
          onChange={(e) => (e.target.value === 'off' ? setDraft({ mmprojPath: null }) : setDraft({ mmprojOffload: e.target.value === 'gpu' }))}
          className="rounded border border-edge bg-ink px-1 py-0.5 text-[11px]"
        >
          <option value="gpu">On the GPU</option>
          {supports && <option value="cpu">On the CPU</option>}
          <option value="off">Don’t load it</option>
        </select>
      </div>
      <p className="mt-0.5 truncate text-[11px] text-muted" title={draft.mmprojPath}>
        {fileName(draft.mmprojPath)}
      </p>
      <p className="mt-0.5 text-[11px] leading-snug text-muted">
        Lets the model read images; without it the model still loads, but silently text-only.{' '}
        {onGpu
          ? `On the GPU an image is read in about a second, for ~${Math.round(projectorMiB)} MiB of VRAM the model's context would otherwise have.`
          : 'On the CPU an image takes a few seconds longer and the model keeps all its VRAM.'}
      </p>
      {why && <p className="mt-0.5 text-[11px] leading-snug text-violet-200/80">{why}</p>}
    </div>
  )
}

const gib = (mib: number): string => `${(mib / 1024).toFixed(1)} GiB`

/** "Try the next quant up": shown once a launch is ready and left VRAM unused. */
function NextQuantNote(): React.JSX.Element | null {
  const offer = useServerStore((s) => s.nextQuant)
  const running = useServerStore((s) => s.status?.config?.modelPath)
  const selectModel = useServerStore((s) => s.selectModel)
  const dismiss = useServerStore((s) => s.dismissNextQuant)
  const [started, setStarted] = useState<string | null>(null)
  if (!offer || offer.forPath !== running) return null
  const download = async (): Promise<void> => {
    if (!offer.repo) return
    try {
      await window.llama.downloads.start(offer.repo, offer.path, offer.size)
      setStarted(offer.path)
    } catch (err) {
      setStarted(`error:${(err as Error).message}`)
    }
  }
  const name = offer.path.split(/[/\\]/).pop()
  return (
    <section className="rounded-md border border-sky-800 bg-sky-950/40 p-2.5 text-xs text-sky-200">
      <p>
        <span className="font-medium">{offer.quant}</span> of this model would fit too: about {gib(offer.extraMiB)} more, with{' '}
        {gib(offer.freeMiB)} free now. It is a higher-quality quant; generation would be about {Math.round(offer.slower * 100)}% slower.
        {offer.repo ? ` It is a ${gib(offer.size / (1024 * 1024))} download from ${offer.repo}.` : ' It is already on disk.'}
      </p>
      {started === offer.path ? (
        <p className="mt-1.5 text-[11px] text-sky-300">Downloading {name}. Pick it in the model list when it is done.</p>
      ) : started?.startsWith('error:') ? (
        <p className="mt-1.5 text-[11px] text-rose-300">{started.slice(6)}</p>
      ) : null}
      <div className="mt-2 flex gap-3">
        {offer.repo ? (
          started !== offer.path && (
            <button type="button" className="hover:underline" onClick={() => void download()}>
              Download it
            </button>
          )
        ) : (
          <button
            type="button"
            className="hover:underline"
            onClick={() => {
              void selectModel(offer.path)
              dismiss()
            }}
          >
            Pick it for the next launch
          </button>
        )}
        <button type="button" className="text-sky-300 hover:underline" onClick={dismiss}>
          Not now
        </button>
      </div>
    </section>
  )
}
