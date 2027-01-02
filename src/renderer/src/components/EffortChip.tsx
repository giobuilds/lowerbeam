import { useEffect } from 'react'
import { EFFORTS, type Effort } from '@shared/effort.js'
import { servedModel } from '@shared/served.js'
import { useEffortStore } from '../state/effortStore.js'
import { useServerStore } from '../state/serverStore.js'
import { Icon } from './Icon.js'
import { ITEM } from './ModelChip.js'
import { Popover } from './Popover.js'

/** How much the model thinks first, in the message box. Only for one that does. */
export function EffortChip(): React.JSX.Element | null {
  const thinks = useServerStore((s) => Boolean(servedModel(s.status, s.activeModel)?.effortLevels))
  const effort = useEffortStore((s) => s.effort)
  const { load, choose } = useEffortStore.getState()
  const failed = (err: unknown): void => useServerStore.setState({ error: err instanceof Error ? err.message : String(err) })
  useEffect(() => void load().catch(failed), [load])
  if (!thinks) return null

  const name = EFFORTS.find(([id]) => id === effort)?.[1]
  const pick = (next: Effort): void => void choose(next).catch(failed)
  return (
    <Popover
      kind="menu"
      label={`Reasoning effort: ${name}`}
      title="Reasoning effort"
      buttonClass="flex h-8 items-center gap-1.5 rounded-md px-2 text-[13px] text-text hover:bg-hover"
      className="w-44 p-1"
      button={
        <>
          <Icon name="brain" className="size-4 text-muted" />
          {name}
          <Icon name="open" className="size-3.5 text-muted" />
        </>
      }
    >
      {(close) => EFFORTS.map(([id, says]) => (
        <button key={id} type="button" role="menuitemradio" aria-checked={id === effort} onClick={() => { close(); pick(id) }} className={ITEM}>
          <span className="flex-1">{says}</span>
          {id === effort && <Icon name="check" className="size-4 text-accent" />}
        </button>
      ))}
    </Popover>
  )
}
