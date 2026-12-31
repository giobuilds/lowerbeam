import type { PageAct } from '@shared/shortcuts.js'
import { Icon, type IconName } from './Icon.js'
import { ITEM } from './ModelChip.js'
import { Popover } from './Popover.js'

const PAGES: [PageAct, string, IconName][] = [
  ['chat:new', 'New chat', 'pen'],
  ['tab:models', 'Models', 'models'],
  ['tab:settings', 'Settings', 'settings']
]
const REST: [PageAct, string][] = [
  ['setup:again', 'Run setup again'],
  ['help:about', 'About Lowerbeam']
]

/** The app's menu: under its button in the title bar, or above it at the foot of the column. */
export function AppMenu({ below, icon, onAct }: { below?: 'right'; icon: 'more' | 'menu'; onAct: (act: PageAct) => void }): React.JSX.Element {
  const item = (close: () => void, act: PageAct, label: string, icon?: IconName): React.JSX.Element => (
    <button
      key={act}
      type="button"
      role="menuitem"
      onClick={() => {
        close()
        onAct(act)
      }}
      className={ITEM}
    >
      {icon && <Icon name={icon} className="size-4 text-muted" />}
      {label}
    </button>
  )
  return (
    <Popover
      kind="menu"
      label="Menu"
      title="Menu"
      below={below}
      buttonClass="grid size-8.5 place-items-center rounded-md text-text hover:bg-hover kde:size-6.5"
      className="w-55 p-1"
      button={<Icon name={icon} className={icon === 'more' ? 'size-4.5 stroke-3' : 'size-4.5'} />}
    >
      {(close) => (
        <>
          {PAGES.map(([act, label, icon]) => item(close, act, label, icon))}
          <div className="mx-0.5 my-1 h-px bg-edge" />
          {REST.map(([act, label]) => item(close, act, label))}
        </>
      )}
    </Popover>
  )
}
