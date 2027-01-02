import { activeConversation, useChatStore } from '../state/chatStore.js'
import { useServerStore } from '../state/serverStore.js'
import { COMPACT_AT, KEEP_RECENT_TURNS, projectedPromptTokens } from '@context/compact.js'
import { compactTokens } from '@shared/codingContext.js'
import { servedModel } from '@shared/served.js'
import { CompactLine, ContextRing } from './ContextRing.js'
import { Toggle } from './page.js'

/**
 * How much of this chat's window is spoken for.
 *
 * A conversation gets `--ctx-size` divided by `--parallel`, not the whole
 * thing, and when it runs out llama.cpp stops mid-sentence with no explanation.
 * The ring is here so that ceiling is visible before it is reached.
 */
export function ContextMeter(): React.JSX.Element | null {
  const conversation = useChatStore(activeConversation)
  const compacting = useChatStore((s) => (conversation ? Boolean(s.compacting[conversation.id]) : false))
  const { compact, setAutoCompact } = useChatStore.getState()
  const notes = useChatStore((s) => s.memoryNotes)
  const limit = useServerStore((s) => servedModel(s.status, s.activeModel)?.contextPerSlot ?? null)

  if (!conversation || !limit) return null

  const used = projectedPromptTokens(conversation, '', notes)
  const reading = `${compactTokens(used)} of ${compactTokens(limit)} tokens`
  return (
    <ContextRing share={Math.min(1, used / limit)} warn={used / limit >= COMPACT_AT} label={`Context: ${reading}`} reading={reading} busy={compacting ? 'Compacting…' : null}>
      <div className="space-y-2 border-t border-edge pt-2.5">
        <div title="Without it, a reply stops in the middle when this is full" className="flex items-center justify-between gap-2 text-text">
          Compact by itself
          <Toggle on={conversation.autoCompact} label="Compact by itself" onChange={(on) => void setAutoCompact(on)} />
        </div>
        <CompactLine
          says={conversation.autoCompact ? `At ${COMPACT_AT * 100}%` : ''}
          disabled={compacting || conversation.messages.length <= KEEP_RECENT_TURNS}
          title="Replace the earlier messages with a summary"
          onCompact={() => void compact()}
        />
      </div>
    </ContextRing>
  )
}
