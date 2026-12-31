import { activeConversation, useChatStore } from '../state/chatStore.js'
import { useServerStore } from '../state/serverStore.js'
import { COMPACT_AT, projectedPromptTokens } from '@context/compact.js'
import { compactTokens } from '@shared/codingContext.js'
import { servedModel } from '@shared/served.js'
import { CompactLine, ContextRing } from './ContextRing.js'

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
  const compact = useChatStore((s) => s.compact)
  const notes = useChatStore((s) => s.memoryNotes)
  const limit = useServerStore((s) => servedModel(s.status, s.activeModel)?.contextPerSlot ?? null)

  if (!conversation || !limit) return null

  const used = projectedPromptTokens(conversation, '', notes)
  const reading = `${compactTokens(used)} of ${compactTokens(limit)} tokens`
  return (
    <ContextRing share={Math.min(1, used / limit)} warn={used / limit >= COMPACT_AT} label={`Context: ${reading}`} reading={reading} busy={compacting ? 'Compacting…' : null}>
      <CompactLine
        says={conversation.autoCompact ? `Compacts at ${COMPACT_AT * 100}%` : 'Does not compact itself'}
        disabled={compacting || conversation.messages.length <= 4}
        title="Replace the earlier messages with a summary"
        onCompact={() => void compact()}
      />
    </ContextRing>
  )
}
