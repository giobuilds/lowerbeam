import { useEffect, useState } from 'react'
import type { CapabilityStatus, ModelCapability } from '@shared/capability.js'
import { servedModels } from '@shared/served.js'
import { useCodingStore } from '../state/codingStore.js'
import { useServerStore } from '../state/serverStore.js'
import { Icon } from './Icon.js'
import { BUTTON, ROWS, Row } from './page.js'
import { useAnswering } from './UseModel.js'

const MODES = [['inspect', 'Ask'], ['edit', 'Edit'], ['run', 'Build']] as const

/**
 * Which modes of Work this model can do, from a test: one that came with the
 * app, or nine short tasks run here. A mode it failed is off in Work. What was
 * seen in the test is behind each mode.
 */
export function MeasureForWork({ path }: { path: string }): React.JSX.Element {
  const measure = useCodingStore((s) => s.measure)
  const error = useCodingStore((s) => s.error)
  const { startMeasure, cancelMeasure } = useCodingStore.getState()
  const status = useServerStore((s) => s.status)
  const served = servedModels(status).find((model) => model.modelPath === path && model.state === 'loaded' && !model.embed)
  const answering = useAnswering()
  const [known, setKnown] = useState<CapabilityStatus | null>(null)
  const [asked, setAsked] = useState(false)

  useEffect(() => {
    void window.llama.coding.measureState().then((state) => useCodingStore.setState({ measure: state }), () => undefined)
  }, [])
  const ended = measure?.state === 'done' ? measure.startedAt : 0
  useEffect(() => {
    let stale = false
    void window.llama.coding.capabilityOf(path).then((state) => { if (!stale) setKnown(state) }, () => undefined)
    return () => {
      stale = true
    }
  }, [path, ended])

  const record = known?.state === 'measured' ? known.record : null
  const mine = known && known.state !== 'none' && measure?.sha256 === known.sha256 ? measure : null
  const running = mine?.state === 'running'
  const failed = mine?.state === 'error' ? mine.error : asked ? error : null
  const context = served?.contextPerSlot
  const hint = running ? `${mine.done} of ${mine.total} done`
    : failed ? <span role="alert" className="text-rose-300">{failed}</span>
    : record && context && context !== record.measured.context ? `Tested with ${record.measured.context.toLocaleString()} tokens of context, and it has ${context.toLocaleString()} now`
    : null
  const why = !served ? 'Use the model first' : answering ? 'Wait for the answer first' : 'Nine short tasks. A 9B model takes about six minutes on an 8 GB card.'

  return (
    <div className={ROWS}>
      <Row label={running ? 'Testing…' : record ? 'Tested' : known ? 'Not tested' : 'Checking…'} hint={hint} title={record ? seen(record) : undefined}>
        {record && !running && MODES.map(([mode, name]) => {
          const { verdict, evidence } = record.modes[mode]
          return (
            <span key={mode} title={evidence} className={`flex shrink-0 items-center gap-1 rounded-full bg-raised px-2.5 py-0.5 text-xs ${verdict === 'cleared' ? 'text-emerald-300' : verdict === 'refused' ? 'text-rose-300' : 'text-muted'}`}>
              {verdict !== 'unmeasured' && <Icon name={verdict === 'cleared' ? 'check' : 'close'} className="size-3" />}
              {name}
              <span className="sr-only">: {verdict === 'cleared' ? 'works' : verdict === 'refused' ? 'does not work' : 'not tested'}. {evidence}</span>
            </span>
          )
        })}
        {running ? (
          <button type="button" onClick={() => void cancelMeasure()} className={BUTTON}>Stop</button>
        ) : known && (!record || record.indicative) && (
          <button type="button" disabled={!served || answering} title={why} onClick={() => { setAsked(true); void startMeasure(served!.id) }} className={BUTTON}>{record ? 'Test again' : 'Test'}</button>
        )}
      </Row>
    </div>
  )
}

/** When it was tested and how each task went. */
function seen({ measured, families, indicative }: ModelCapability): string {
  return [
    `${measured.on}, ${measured.build}`,
    ...(indicative
      ? indicative.tasks.map((task) => `${task.passed ? '✓' : '✗'} ${task.id}: ${task.note}`)
      : families.map((one) => `${one.family}: ${one.passed} of ${one.of} ${one.unit}`))
  ].join('\n')
}
