import { useEffect, useState } from 'react'
import { Icon, type IconName } from './Icon.js'

export const ACTION = 'grid size-7 shrink-0 place-items-center rounded-md text-muted hover:bg-hover hover:text-text'

/** One small button under a message. */
export function Action({ icon, label, title, onClick }: { icon: IconName; label: string; title?: string; onClick: () => void }): React.JSX.Element {
  return (
    <button type="button" title={title ?? label} onClick={onClick} className={ACTION}>
      <Icon name={icon} />
      <span className="sr-only">{label}</span>
    </button>
  )
}

/** Shows for a moment that it is done: nothing else on the page would. */
export function CopyAction({ text }: { text: string }): React.JSX.Element {
  const [copied, setCopied] = useState(false)
  useEffect(() => {
    if (!copied) return
    const timer = setTimeout(() => setCopied(false), 1500)
    return () => clearTimeout(timer)
  }, [copied])
  return (
    <Action
      icon={copied ? 'check' : 'copy'}
      label={copied ? 'Copied' : 'Copy'}
      onClick={() => void navigator.clipboard.writeText(text).then(() => setCopied(true), () => {})}
    />
  )
}

/** Opens and closes the settings of a chat or of Work, in the header. */
export function SettingsAction({ open, onToggle }: { open: boolean; onToggle: () => void }): React.JSX.Element {
  return (
    <button type="button" aria-expanded={open} title={open ? 'Hide settings' : 'Settings'} onClick={onToggle} className={`grid size-8 shrink-0 place-items-center rounded-md hover:bg-hover ${open ? 'bg-hover text-accent' : 'text-muted hover:text-text'}`}>
      <Icon name="settings" className="size-4.5" />
      <span className="sr-only">{open ? 'Hide settings' : 'Settings'}</span>
    </button>
  )
}
