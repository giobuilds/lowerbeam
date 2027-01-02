import type { CodingConversation, JournalEvent } from '@shared/coding.js'
import { codingContext, compactWaits } from '@shared/codingContext.js'
import { taskFileName, taskMarkdown } from '@shared/workTasks.js'
import { useCodingStore } from '../state/codingStore.js'
import { MoreMenu } from './MoreMenu.js'

const NO_EVENTS: JournalEvent[] = []

/** What can be done with a whole task. Only one that is going on has anything to compact. */
export function WorkMenu({ task }: { task: CodingConversation }): React.JSX.Element {
  const live = task.runs.find((run) => run.outcome === 'running')
  const events = useCodingStore((s) => (live && s.events[live.id]) ?? NO_EVENTS)
  const askedAt = useCodingStore((s) => (live ? s.compactAsked[live.id] : undefined))
  const starting = useCodingStore((s) => s.starting)
  const { compact, removeConversation } = useCodingStore.getState()
  const compacting = compactWaits(events, askedAt) || codingContext(events).compacting
  return (
    <MoreMenu
      what="task"
      says="Files that were applied stay."
      onDelete={live || starting ? null : () => void removeConversation(task.id)}
      entries={(keep) => [
        { icon: 'download', label: 'Export as Markdown', onClick: () => keep(window.llama.chat.saveFile(taskFileName(task), taskMarkdown(task, useCodingStore.getState().events))) },
        { icon: 'summarise', label: 'Compact', title: live ? 'Replace the earlier steps with a summary' : 'While the model works', disabled: !live || compacting, onClick: () => void (live && compact(live.id)) }
      ]}
    />
  )
}
