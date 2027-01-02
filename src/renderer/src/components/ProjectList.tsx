import { useMemo, useState } from 'react'
import { groupCodingConversations, waitingFor, type JournalEvent } from '@shared/coding.js'
import { fileName, shortPath } from '@shared/paths.js'
import { findTasks } from '@shared/workTasks.js'
import { useCodingStore } from '../state/codingStore.js'
import { ColumnTop } from './ColumnTop.js'
import { Icon } from './Icon.js'
import { ICON_BUTTON, LABEL, row } from './sidebarRow.js'

const NO_EVENTS: JournalEvent[] = []

/** The projects in the column on the left, and what was asked in each. */
export function ProjectList(): React.JSX.Element {
  const project = useCodingStore((s) => s.project)
  const pickProject = useCodingStore((s) => s.pickProject)
  const collapsedProjects = useCodingStore((s) => s.collapsedProjects)
  const toggleProjectCollapsed = useCodingStore((s) => s.toggleProjectCollapsed)
  const runs = useCodingStore((s) => s.runs)
  const events = useCodingStore((s) => s.events)
  const activeConversationId = useCodingStore((s) => s.activeConversationId)
  const newConversation = useCodingStore((s) => s.newConversation)
  const starting = useCodingStore((s) => s.starting)
  const open = useCodingStore((s) => s.open)
  const remove = useCodingStore((s) => s.removeConversation)
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null)
  const [query, setQuery] = useState('')

  const conversations = useMemo(() => groupCodingConversations(runs), [runs])
  const projects = useMemo(() => [...new Set([...(project ? [project] : []), ...conversations.map((c) => c.projectRoot)])], [project, conversations])
  // While something is looked for, only what was found is there, in closed projects too.
  const found = useMemo(() => findTasks(conversations, query), [conversations, query])
  const shown = found ? projects.filter((root) => conversations.some((c) => c.projectRoot === root && found.has(c.id))) : projects

  return (
    <>
      <ColumnTop icon="folder" label="Open folder" search="Search tasks" disabled={starting} query={query} onAct={() => void pickProject()} onQuery={setQuery} />
      {shown.length > 0 && !found && <p className={LABEL}>Projects</p>}
      {found?.size === 0 && <p role="status" className={LABEL}>Nothing found</p>}
      <div className="min-h-0 flex-1 overflow-y-auto">
        {shown.map((root, index) => {
          const group = conversations.filter((c) => c.projectRoot === root && (!found || found.has(c.id)))
          const collapsed = !found && collapsedProjects.includes(root)
          const selected = project === root
          const working = group.some((conversation) => conversation.runs.some((run) => run.outcome === 'running'))
          const listId = `coding-project-conversations-${index}`
          // Two folders of one name are told apart by the folder they are in.
          const label = projects.some((other) => other !== root && fileName(other) === fileName(root)) ? shortPath(root) : fileName(root)
          return (
            <div key={root}>
              <div className="flex items-center">
                <button
                  type="button"
                  disabled={found !== null}
                  title={root}
                  aria-expanded={!collapsed}
                  aria-controls={listId}
                  aria-label={`${label}, ${group.length} task${group.length === 1 ? '' : 's'}${selected ? ', current project' : ''}${working ? ', working' : ''}`}
                  onClick={() => {
                    if (!collapsed && group.some((c) => c.id === confirmDelete)) setConfirmDelete(null)
                    toggleProjectCollapsed(root)
                  }}
                  className={`flex h-8 min-w-0 flex-1 items-center gap-1.5 rounded-md px-2.5 text-left text-xs font-semibold enabled:hover:bg-hover ${selected ? 'text-text' : 'text-muted'}`}
                >
                  <Icon name={collapsed ? 'closed' : 'open'} className="size-3.5" />
                  <Icon name="folder" className="size-3.5" />
                  <span className="min-w-0 flex-1 truncate">{label}</span>
                  {collapsed && working && <span aria-hidden="true" className="size-1.5 shrink-0 animate-pulse rounded-full bg-accent" />}
                </button>
                <button type="button" disabled={starting} onClick={() => newConversation(root)} aria-label={`New task in ${label}`} title="New task" className={ICON_BUTTON}>
                  <Icon name="plus" />
                </button>
              </div>
              <ul id={listId} hidden={collapsed}>
                {!collapsed && group.map((conversation) => {
                  const running = conversation.runs.some((run) => run.outcome === 'running')
                  const waits = conversation.runs.some((run) => waitingFor(run, events[run.id] ?? NO_EVENTS) !== null)
                  const current = conversation.id === activeConversationId
                  return (
                    <li key={conversation.id} className="group relative">
                      <button
                        type="button"
                        disabled={starting}
                        title={conversation.title}
                        onClick={() => { setConfirmDelete(null); void open(conversation.id) }}
                        aria-current={current ? 'true' : undefined}
                        className={`${row(current)} w-full pl-7 ${waits ? '' : 'group-hover:pr-9'}`}
                      >
                        {running && !waits ? (
                          <span className="grid size-4 shrink-0 place-items-center"><span className="size-1.5 animate-pulse rounded-full bg-accent" /><span className="sr-only">Working: </span></span>
                        ) : (
                          <Icon name="work" />
                        )}
                        <span className="min-w-0 flex-1 truncate">{conversation.title}</span>
                        {waits && <span className="shrink-0 text-[11px] font-normal text-amber-200">Waiting for you</span>}
                      </button>
                      {found?.get(conversation.id) && <p className="mb-1.5 line-clamp-2 pl-13.5 pr-2.5 text-[11px] text-muted">{found.get(conversation.id)}</p>}
                      {confirmDelete === conversation.id ? (
                        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 pb-2 pl-7 pr-2.5 text-xs">
                          <span className="w-full text-muted">Delete it? Applied files stay.</span>
                          <button type="button" disabled={starting || running} onClick={() => { setConfirmDelete(null); void remove(conversation.id) }} className="text-rose-300 hover:underline">Delete</button>
                          <button type="button" onClick={() => setConfirmDelete(null)} className="text-muted hover:underline">Cancel</button>
                        </div>
                      ) : (
                        !running && (
                          <button type="button" disabled={starting} aria-label={`Delete task: ${conversation.title}`} title="Delete" onClick={() => setConfirmDelete(conversation.id)}
                            className="pointer-events-none absolute right-0.5 top-0.5 grid size-7.5 place-items-center rounded-md text-muted opacity-0 hover:text-rose-300 focus-visible:opacity-100 group-hover:pointer-events-auto group-hover:opacity-100">
                            <Icon name="trash" />
                          </button>
                        )
                      )}
                    </li>
                  )
                })}
              </ul>
            </div>
          )
        })}
      </div>
    </>
  )
}
