import { useEffect, useState } from 'react'
import type { ConversationSearchHitView, ConversationSummaryView } from '@shared/types.js'
import { useChatStore } from '../state/chatStore.js'
import { Icon } from './Icon.js'
import { ICON_BUTTON, LABEL, ROW, row } from './sidebarRow.js'

const when = (ts: number): string => new Date(ts).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' })

/** The chats in the column on the left. */
export function ChatList(): React.JSX.Element {
  const conversations = useChatStore((s) => s.conversations)
  const activeId = useChatStore((s) => s.activeId)
  // Conversations generating in the background get a live indicator, so work
  // continuing off-screen is visible rather than silent.
  const streamingIds = useChatStore((s) => Object.keys(s.streams).join(','))
  const streaming = new Set(streamingIds ? streamingIds.split(',') : [])
  const open = useChatStore((s) => s.open)
  const create = useChatStore((s) => s.create)
  const remove = useChatStore((s) => s.remove)
  const [searching, setSearching] = useState(false)
  const [query, setQuery] = useState('')
  const [hits, setHits] = useState<ConversationSearchHitView[] | null>(null)

  // Searched once typing pauses: it reads every conversation on disk.
  useEffect(() => {
    if (!query.trim()) {
      setHits(null)
      return
    }
    const timer = setTimeout(() => {
      void window.llama.chat.search(query).then(setHits, () => setHits([]))
    }, 200)
    return () => clearTimeout(timer)
  }, [query])

  const search = (on: boolean): void => {
    setSearching(on)
    setQuery('')
  }
  const shown: Array<ConversationSummaryView & Partial<Pick<ConversationSearchHitView, 'where' | 'snippet'>>> = hits ?? conversations

  return (
    <>
      <div className="flex items-center">
        <button type="button" onClick={() => void create()} className={`${ROW} font-semibold hover:bg-hover`}>
          <Icon name="pen" />
          New chat
        </button>
        <button type="button" onClick={() => search(!searching)} aria-label="Search chats" aria-expanded={searching} title="Search chats" className={ICON_BUTTON}>
          <Icon name="search" />
        </button>
      </div>
      {searching && (
        <input
          autoFocus
          aria-label="Search chats"
          type="search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => e.key === 'Escape' && search(false)}
          placeholder="Search chats"
          spellCheck={false}
          className="w-full rounded-md border border-field bg-ink px-2.5 py-1.5 text-xs outline-none focus:border-accent"
        />
      )}
      {shown.length > 0 && !hits && <p className={LABEL}>Recent</p>}
      {hits && hits.length === 0 && <p role="status" className={LABEL}>Nothing found</p>}
      <ul className="min-h-0 flex-1 overflow-y-auto">
        {shown.map((c) => (
          <li key={c.id} className="group relative">
            <button type="button" onClick={() => void open(c.id)} title={`${c.title}\n${when(c.updatedAt)}`} aria-current={c.id === activeId ? 'true' : undefined} className={`${row(c.id === activeId)} w-full group-hover:pr-9`}>
              {streaming.has(c.id) ? (
                <span className="grid size-4 shrink-0 place-items-center"><span className="size-1.5 animate-pulse rounded-full bg-accent" /><span className="sr-only">Answering: </span></span>
              ) : (
                <Icon name="chat" />
              )}
              <span className="min-w-0 flex-1 truncate">{c.title}</span>
            </button>
            {c.where === 'message' && c.snippet && <p className="line-clamp-2 pb-1.5 pl-9 pr-2.5 text-[11px] text-muted">{c.snippet}</p>}
            <button
              type="button"
              aria-label={`Delete chat: ${c.title}`}
              title="Delete"
              onClick={() => void remove(c.id)}
              className="pointer-events-none absolute right-0.5 top-0.5 grid size-7.5 place-items-center rounded-md text-muted opacity-0 hover:text-rose-300 focus-visible:opacity-100 group-hover:pointer-events-auto group-hover:opacity-100"
            >
              <Icon name="trash" />
            </button>
          </li>
        ))}
      </ul>
    </>
  )
}
