import { useEffect, useState } from 'react'
import { assignSensors, formatGpuReadout } from '@shared/gpuReadout.js'
import { buildName, buildOrigin, offerSentence, rollbackSentence } from '@shared/llamaOffer.js'
import type { BinaryInfo, GpuDevice, GpuSensor, LlamaDownloadProgress, LlamaUpdateView, ServerPhase } from '@shared/types.js'
import { useServerStore } from '../state/serverStore.js'
import { useGpuSensors } from './gpuSensors.js'
import { GraphicsChoice } from './GraphicsChoice.js'
import { Icon } from './Icon.js'
import { ITEM } from './ModelChip.js'
import { BuildProgress, IncludedMissing, OfficialBuild, useOwnBuild } from './OfficialBuild.js'
import { BUTTON, PRIMARY, Problem, ROWS, Row, Section, TAG, Toggle } from './page.js'
import { Popover } from './Popover.js'

const DOT: Record<ServerPhase, { says: string; color: string }> = {
  stopped: { says: 'Stopped', color: 'bg-field' },
  starting: { says: 'Starting', color: 'animate-pulse bg-amber-400' },
  loading: { says: 'Loading a model', color: 'animate-pulse bg-amber-400' },
  ready: { says: 'Running', color: 'bg-emerald-400' },
  degraded: { says: 'Not answering well', color: 'animate-pulse bg-orange-400' },
  stopping: { says: 'Stopping', color: 'animate-pulse bg-field' },
  crashed: { says: 'Stopped by itself', color: 'bg-rose-500' }
}

/** llama.cpp, which runs the models: which build it is, and the graphics card it has. */
export function Engine(): React.JSX.Element {
  const { status, binary, binaries, managed, bundled, devices } = useServerStore()
  const { selectBinary, adoptBinaries, refreshDevices } = useServerStore.getState()
  const phase = status?.phase ?? 'stopped'
  const live = phase !== 'stopped' && phase !== 'crashed'
  const sensors = assignSensors(devices, useGpuSensors())
  const [offering, setOffering] = useState(false)
  const [removing, setRemoving] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)
  const own = useOwnBuild()

  // A model that has started or stopped has taken or given back graphics memory.
  const settled = phase === 'ready' || !live
  const known = Boolean(binary?.path)
  useEffect(() => {
    if (settled && known) void refreshDevices()
  }, [settled, phase, known, refreshDevices])

  if (!binary) return <Section title="Engine"><div className={`${ROWS} h-11`} /></Section>
  if (!binary.path) {
    return (
      <Section title="Engine">
        <div className="flex flex-col gap-3">
          {bundled && <IncludedMissing />}
          {!bundled?.only && <OfficialBuild />}
        </div>
      </Section>
    )
  }

  const originOf = (one: BinaryInfo): string | null => buildOrigin(one, bundled, managed)
  const failed = (err: unknown): void => setProblem(err instanceof Error ? err.message : String(err))
  const remove = async (): Promise<void> => {
    setRemoving(false)
    await window.llama.official.remove().then(adoptBinaries, failed)
  }
  const said = problem ?? own.error

  return (
    <Section title="Engine">
      <div className="flex flex-col gap-2">
        {said && <Problem onDismiss={() => { setProblem(null); own.clear() }}>{said}</Problem>}
        <div className={ROWS}>
          <div className="relative flex min-h-11 items-center gap-2.5 px-3.5 py-1.5 text-[13px]">
            <span role="img" aria-label={DOT[phase].says} title={DOT[phase].says} className={`size-2 shrink-0 rounded-full ${DOT[phase].color}`} />
            <span className="shrink-0 font-semibold">llama.cpp {buildName(binary.version)}</span>
            <span className="min-w-0 flex-1 truncate text-muted" title={binary.path}>{originOf(binary) ?? 'Your own'}</span>
            {status?.adopted && phase === 'ready' && <span className={TAG} title={`Lowerbeam found it running (process ${status.pid})`}>Was already running</span>}
            <Popover kind="menu" label="llama.cpp options" title="More" below="right" className="max-h-80 w-72 overflow-y-auto p-1" button={<Icon name="more" />} buttonClass="grid size-7 place-items-center rounded-md text-muted hover:bg-hover hover:text-text">
              {(close) => {
                const item = (label: string, does: () => void): React.JSX.Element => (
                  <button type="button" role="menuitem" disabled={live} title={live ? 'Stop the model first' : undefined} onClick={() => { close(); does() }} className={ITEM}>{label}</button>
                )
                return (
                  <>
                    {binaries.length > 1 && (
                      <>
                        {binaries.map((one) => (
                          <button key={one.path} type="button" role="menuitemradio" aria-checked={one.path === binary.path} disabled={live} title={live ? 'Stop the model first' : one.path} onClick={() => { close(); void selectBinary(one.path) }} className={ITEM}>
                            <span className="min-w-0 flex-1 truncate">{buildName(one.version)} <span className="text-muted">{originOf(one) ?? one.path}</span></span>
                            {one.path === binary.path && <Icon name="check" className="size-4 text-accent" />}
                          </button>
                        ))}
                        <div className="mx-1 my-1 h-px bg-edge" />
                      </>
                    )}
                    {!bundled?.only && item('Download official build…', () => setOffering(true))}
                    {item('Use my own build…', () => void own.pick())}
                    {managed && item('Open the downloaded build', () => void window.llama.official.open().catch(failed))}
                    {managed && item('Remove the downloaded build', () => setRemoving(true))}
                  </>
                )
              }}
            </Popover>
          </div>
          {removing && (
            <Row label="Remove the downloaded llama.cpp?">
              <button type="button" disabled={live} onClick={() => void remove()} className={`${BUTTON} text-rose-300`}>Remove</button>
              <button type="button" onClick={() => setRemoving(false)} className={BUTTON}>Keep</button>
            </Row>
          )}
          <Updates disabled={live} />
          {devices.length === 0
            ? <Row label="No graphics card" hint="Models run on the processor." />
            : devices.map((device, i) => <Card key={device.id} device={device} sensor={sensors[i]} />)}
          <GraphicsChoice disabled={live} />
        </div>
        {offering && !live && <OfficialBuild onClose={() => setOffering(false)} />}
      </div>
    </Section>
  )
}

/** A graphics card, how much of its memory is used, and how hard it works. */
function Card({ device, sensor }: { device: GpuDevice; sensor: GpuSensor | null | undefined }): React.JSX.Element {
  const used = device.totalMiB - device.freeMiB
  const { figures, note } = sensor ? formatGpuReadout(sensor) : { figures: null, note: null }
  return (
    <div className="flex flex-col gap-1.5 px-3.5 py-2.5 text-[13px]">
      <div className="flex gap-3">
        <span className="min-w-0 flex-1 truncate font-medium" title={device.id}>{device.name}</span>
        <span className="shrink-0 tabular-nums text-muted" title="Graphics memory in use">{(used / 1024).toFixed(1)} of {(device.totalMiB / 1024).toFixed(1)} GB</span>
      </div>
      <div className="h-2 overflow-hidden rounded-full bg-raised">
        <div className="h-full rounded-full bg-accent" style={{ width: `${Math.min(100, (used / device.totalMiB) * 100)}%` }} />
      </div>
      {figures && <p className="text-xs text-muted" title="Temperature, power and clock">{figures}{note && <span className="text-amber-200"> · {note}</span>}</p>}
    </div>
  )
}

/**
 * The daily check, for the build that was downloaded here. It is hidden when
 * another one is used. Nothing is installed until Install.
 */
function Updates({ disabled }: { disabled: boolean }): React.JSX.Element | null {
  const managed = useServerStore((s) => s.managed)
  const binary = useServerStore((s) => s.binary)
  const adopt = useServerStore((s) => s.adoptBinaries)
  const [view, setView] = useState<LlamaUpdateView | null>(null)
  const [busy, setBusy] = useState(false)
  const [progress, setProgress] = useState<LlamaDownloadProgress | null>(null)
  const [error, setError] = useState<string | null>(null)
  const failed = (err: unknown): void => setError(err instanceof Error ? err.message : String(err))

  useEffect(() => {
    let news = false
    let live = true
    const stop = window.llama.official.onUpdate((next) => {
      news = true
      setView(next)
    })
    void window.llama.official.update().then((next) => {
      if (live && !news) setView(next)
    })
    return () => {
      live = false
      stop()
    }
  }, [binary?.path, managed?.path])
  useEffect(() => window.llama.official.onProgress(setProgress), [])

  if (!managed || binary?.path !== managed.path || !view) return null

  const run = async (action: 'install' | 'back'): Promise<void> => {
    setError(null)
    setBusy(true)
    setProgress(null)
    try {
      adopt(action === 'install' ? await window.llama.official.installUpdate() : await window.llama.official.restoreUpdate())
    } catch (err) {
      failed(err)
    } finally {
      // The action's error is the one to show.
      await window.llama.official.update().then(setView, () => undefined)
      setBusy(false)
    }
  }
  const change = (enabled: boolean): void => {
    setView({ ...view, enabled, offerTag: enabled ? view.offerTag : null })
    void window.llama.official.setUpdate(enabled ? 'on' : 'off').then(setView, failed)
  }
  const off = disabled || busy
  const why = disabled ? 'Stop the model first' : undefined
  return (
    <>
      <Row label="Look for newer builds" hint={error ? <span role="alert" className="text-rose-300">{error}</span> : 'Asks GitHub once a day.'}>
        {view.rollbackTag && !busy && <button type="button" disabled={off} title={why} onClick={() => void run('back')} className={BUTTON}>{rollbackSentence(view.rollbackTag)}</button>}
        <Toggle on={view.enabled} label="Look for newer builds" disabled={busy} onChange={change} />
      </Row>
      {view.offerTag && (
        <Row label={offerSentence(view.offerTag)}>
          <button type="button" disabled={off} title={why} onClick={() => void run('install')} className={PRIMARY}>Install</button>
        </Row>
      )}
      {busy && <div className="px-3.5 py-2.5"><BuildProgress progress={progress} /></div>}
    </>
  )
}
