import { shortPath } from '@shared/paths.js'
import { useCodingStore } from '../state/codingStore.js'
import { Icon } from './Icon.js'
import { BUTTON, IconButton, Toggle } from './page.js'
import { Popover } from './Popover.js'

/**
 * What the next run may reach beyond the project: folders to read, and for
 * commands the network and installs. It is set here and nowhere else, never
 * asked for in the middle of a run, and how much there is stays in view.
 */
export function AccessChip({ disabled }: { disabled: boolean }): React.JSX.Element {
  const mode = useCodingStore((s) => s.mode)
  const terms = useCodingStore((s) => s.terms)
  const sandbox = useCodingStore((s) => s.sandbox)
  const { setTerms, addReadRoot, removeReadRoot } = useCodingStore.getState()
  const runs = mode === 'run' && sandbox?.ok === true
  const given = [...(runs && terms.network ? ['Network'] : []), ...(runs && terms.install ? ['Package installs'] : []), ...terms.alsoRead]
  const row = (key: 'network' | 'install', label: string, does: string): React.JSX.Element => (
    <div title={runs ? does : 'Only Build runs commands'} className={`flex items-center gap-2 ${runs ? '' : 'text-muted'}`}>
      <span className="flex-1">{label}</span>
      <Toggle on={runs && terms[key]} label={label} disabled={!runs} onChange={(on) => setTerms({ [key]: on })} />
    </div>
  )
  return (
    <Popover
      kind="dialog"
      align="left"
      label={given.length ? `Access: ${given.join(', ')}` : 'Access'}
      title={given.length ? given.join('\n') : 'What the next run may reach'}
      disabled={disabled}
      buttonClass={`flex h-8 items-center gap-1.5 rounded-md px-2 text-[13px] hover:bg-hover disabled:opacity-40 ${given.length ? 'text-amber-200' : 'text-muted hover:text-text'}`}
      className="flex w-72 flex-col gap-2.5 p-3 text-[13px]"
      button={<><Icon name="lock" />Access{given.length > 0 && <span className="rounded-full bg-raised px-1.5 text-xs">{given.length}</span>}</>}
    >
      {() => (
        <>
          {row('network', 'Network', 'Commands may use the network')}
          {row('install', 'Package installs', 'Commands may install packages, in the copy only')}
          <div className="flex items-center gap-2 border-t border-edge pt-2.5">
            <span className="flex-1">Read other folders</span>
            <button type="button" onClick={() => void addReadRoot()} className={BUTTON}>Add</button>
          </div>
          {terms.alsoRead.map((dir) => (
            <div key={dir} className="flex items-center gap-2 pl-0.5 text-muted">
              <Icon name="folder" />
              <span title={dir} className="min-w-0 flex-1 truncate">{shortPath(dir)}</span>
              <IconButton icon="close" label={`Remove ${shortPath(dir)}`} onClick={() => removeReadRoot(dir)} />
            </div>
          ))}
        </>
      )}
    </Popover>
  )
}
