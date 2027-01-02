import { KEEP_RECENT_TURNS } from '@context/compact.js'
import { servedModel } from '@shared/served.js'
import type { ConversationView } from '@shared/types.js'
import { useChatStore } from '../state/chatStore.js'
import { useServerStore } from '../state/serverStore.js'
import { MoreMenu } from './MoreMenu.js'

/** What can be done with a whole chat. Where a file goes is asked by the system. */
export function ChatMenu({ chat, settings, onSettings }: { chat: ConversationView; settings: boolean; onSettings: () => void }): React.JSX.Element {
  const ready = useServerStore((s) => Boolean(servedModel(s.status, s.activeModel)))
  const compacting = useChatStore((s) => Boolean(s.compacting[chat.id]))
  const { compact, remove } = useChatStore.getState()
  return (
    <MoreMenu
      what="chat"
      says="It cannot be brought back."
      onDelete={() => void remove(chat.id)}
      entries={(keep) => [
        { icon: 'settings', label: settings ? 'Hide settings' : 'Settings', onClick: onSettings },
        { icon: 'download', label: 'Export as Markdown', onClick: () => keep(window.llama.chat.export(chat.id, 'md')) },
        { icon: 'download', label: 'Export as JSON', onClick: () => keep(window.llama.chat.export(chat.id, 'json')) },
        { icon: 'summarise', label: 'Compact', title: 'Replace the earlier messages with a summary', disabled: !ready || compacting || chat.messages.length <= KEEP_RECENT_TURNS, onClick: () => void compact(chat.id) }
      ]}
    />
  )
}
