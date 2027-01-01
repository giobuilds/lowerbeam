import { useMemo, useRef, useState } from 'react'
import { useAutoSize } from './useAutoSize.js'
import type { ChatMessageView } from '@shared/types.js'
import { renderMarkdown } from '../api/markdown.js'
import { copyCode } from './copyCode.js'
import { StreamingMarkdown } from './StreamingMarkdown.js'
import { ToolCalls } from './ToolCalls.js'
import { ReportAnswer } from './ReportAnswer.js'
import { Icon, type IconName } from './Icon.js'
import { ACTION, Action, CopyAction } from './MessageActions.js'
import { ITEM } from './ModelChip.js'
import { Popover } from './Popover.js'
import { thoughtLabel } from '@shared/thought.js'
import { FileCard, useSaveFile } from './FileCard.js'
import { chatFile, pdfName, replyFileName, type ChatFile } from '@shared/chatFiles.js'
import { useServerStore } from '../state/serverStore.js'
import { servedModel } from '@shared/served.js'

/**
 * One turn. Assistant content is markdown-rendered (and sanitised in
 * renderMarkdown); user content is shown as plain text, since a user typing
 * asterisks means asterisks.
 */
/**
 * Why a reply stops mid-sentence, said in full.
 *
 * The window a chat gets is the server's context divided by the number of
 * concurrent chats, which is the part nobody guesses — and a thinking model
 * spends that budget on reasoning before it writes a word, so the reply can
 * end with nothing visible at all.
 */
function RanOutOfContext({
  usage
}: {
  usage: ChatMessageView['usage']
}): React.JSX.Element {
  const limit = useServerStore((s) => servedModel(s.status, s.activeModel)?.contextPerSlot ?? null)
  const slots = useServerStore((s) => s.status?.config?.parallel ?? null)
  const used = usage ? (usage.cacheTokens ?? 0) + usage.promptTokens + usage.predictedTokens : null

  return (
    <p className="mt-2 rounded border border-amber-800 bg-amber-950/40 p-2 text-xs leading-relaxed text-amber-100">
      This reply stopped because it filled the context window
      {used && limit ? ` — ${used.toLocaleString()} of ${limit.toLocaleString()} tokens` : ''}, not
      because the model had finished.{' '}
      {slots && slots > 1 && limit
        ? `This chat gets ${limit.toLocaleString()} tokens because the server's context is shared between ${slots} concurrent chats; running fewer slots, or a larger context, gives each chat more room. `
        : 'A longer context gives it more room: open the model under Models. '}
      Reasoning counts towards the same budget, so a model that thinks at length
      can use it up before writing an answer.
    </p>
  )
}

export function Message({
  message,
  streaming,
  onEdit,
  onDelete,
  onRegenerate,
  onSearch,
  canRegenerate
}: {
  message: ChatMessageView
  streaming: boolean
  onEdit: (content: string) => void
  onDelete: () => void
  onRegenerate: () => void
  /** Answer again from a web search. Absent when this reply made one. */
  onSearch?: () => void
  canRegenerate: boolean
}): React.JSX.Element {
  const [editing, setEditing] = useState(false)
  const [draft, setDraft] = useState(message.content)
  const [showReasoning, setShowReasoning] = useState(false)
  const editRef = useRef<HTMLTextAreaElement>(null)
  // An edit box may hold a long message, so it is allowed more room than the
  // composer before it starts scrolling.
  useAutoSize(editRef, draft, 420)
  const isUser = message.role === 'user'

  const html = useMemo(
    () => (isUser || streaming ? '' : renderMarkdown(message.content)),
    [isUser, streaming, message.content]
  )

  // A file that was made is shown as one, under the reply. Every other call,
  // a file that failed among them, stays in the list above it.
  const calls = message.toolCalls ?? []
  const files = useMemo(
    () => (message.toolCalls ?? []).flatMap((call): ChatFile | ChatFile[] => chatFile(call) ?? []),
    [message.toolCalls]
  )
  const otherCalls = files.length ? calls.filter((call) => !chatFile(call)) : calls
  const { note, save } = useSaveFile()
  const items: [IconName, string, () => void][] = [
    ...(message.content.trim() ? [
      ['file', 'Save as file', () => void save({ name: replyFileName(message.content), content: message.content })],
      ['file', 'Save as PDF', () => void save({ name: pdfName(replyFileName(message.content)), content: message.content })]
    ] satisfies [IconName, string, () => void][] : []),
    ...(canRegenerate && onSearch ? [['search', 'Search the web', onSearch]] satisfies [IconName, string, () => void][] : []),
    ['trash', 'Delete', onDelete]
  ]

  if (editing) {
    return (
      <div className="group px-6 py-4">
        <textarea
          aria-label="Edit message"
          ref={editRef}
          autoFocus
          rows={1}
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          className="w-full resize-y rounded-md border border-accent bg-ink p-3 text-sm outline-none"
        />
        <div className="mt-2 flex gap-2">
          <button
            type="button"
            onClick={() => {
              setEditing(false)
              if (draft.trim() && draft !== message.content) onEdit(draft.trim())
            }}
            className="rounded bg-accent px-3 py-1 text-xs font-medium text-ink hover:brightness-110"
          >
            Save &amp; resend
          </button>
          <button
            type="button"
            onClick={() => {
              setDraft(message.content)
              setEditing(false)
            }}
            className="rounded border border-edge px-3 py-1 text-xs hover:border-accent"
          >
            Cancel
          </button>
        </div>
      </div>
    )
  }

  return (
    <div className={`group px-6 pt-2 ${isUser ? '' : 'pb-2'}`}>
      <div className={`mx-auto flex max-w-3xl flex-col ${isUser ? 'items-end' : ''}`}>
        <div className={isUser ? 'max-w-[75%] rounded-bubble bg-bubble px-4 py-2.5' : 'min-w-0'}>
          {message.reasoning && (
            <div className="mb-2">
              <button
                type="button"
                onClick={() => setShowReasoning((v) => !v)}
                aria-expanded={showReasoning}
                className="-ml-1 flex items-center gap-1.5 rounded-md px-1 py-0.5 text-xs text-muted hover:bg-hover hover:text-text"
              >
                <Icon name="brain" className="size-3.5" />
                {thoughtLabel(message.thoughtMs, streaming && !message.thoughtMs)}
                <Icon name={showReasoning ? 'open' : 'closed'} className="size-3.5" />
              </button>
              {showReasoning && (
                <p className="mt-1.5 whitespace-pre-wrap break-words border-l-2 border-edge pl-3 text-[13px] leading-5 text-muted">
                  {message.reasoning}
                </p>
              )}
            </div>
          )}

          {otherCalls.length > 0 && <ToolCalls calls={otherCalls} />}

          {message.images && message.images.length > 0 && (
            <div className="mb-2 flex flex-wrap gap-2">
              {message.images.map((src, i) => (
                <img
                  key={i}
                  src={src}
                  alt={`Attached image ${i + 1}`}
                  className="max-h-64 rounded border border-edge object-contain"
                />
              ))}
            </div>
          )}

          {isUser ? (
            <p className="whitespace-pre-wrap break-words text-[15px] leading-6 text-text">
              {message.content}
            </p>
          ) : streaming ? (
            <StreamingMarkdown source={message.content} onClick={copyCode} />
          ) : (
            <div
              className="markdown text-[15px] text-text"
              onClick={copyCode}
              // Sanitised in renderMarkdown; model output is never trusted raw.
              dangerouslySetInnerHTML={{ __html: html }}
            />
          )}

          {streaming && <span className="ml-0.5 inline-block h-4 w-2 animate-pulse bg-accent align-text-bottom" />}

          {files.map((file, i) => <FileCard key={i} file={file} />)}

          {message.error && (
            <p className="mt-2 rounded border border-rose-800 bg-rose-950/50 p-2 text-xs text-rose-200">
              {message.error}
            </p>
          )}

          {message.ranOutOfContext && <RanOutOfContext usage={message.usage} />}
        </div>

        {!streaming && (
          <div role="group" aria-label={isUser ? 'Your message' : 'Reply'} className={`relative mt-1 flex h-7 max-w-full items-center gap-0.5 text-[11px] text-muted ${isUser ? 'opacity-0 transition-opacity focus-within:opacity-100 group-hover:opacity-100' : '-ml-1.5'}`}>
            <CopyAction text={message.content} />
            {isUser ? (
              <>
                <Action icon="pen" label="Edit" onClick={() => setEditing(true)} />
                <Action icon="trash" label="Delete" onClick={onDelete} />
              </>
            ) : (
              <>
                {canRegenerate && <Action icon="retry" label="Retry" onClick={onRegenerate} />}
                <ReportAnswer answer={message.content} model={message.model} />
                <Popover kind="menu" label="More" title="More" below="left" buttonClass={ACTION} className="w-48 p-1" button={<Icon name="more" className="size-4 stroke-3" />}>
                  {(close) => items.map(([icon, label, run]) => (
                    <button key={label} type="button" role="menuitem" onClick={() => { close(); run() }} className={ITEM}>
                      <Icon name={icon} className="size-4 text-muted" />
                      {label}
                    </button>
                  ))}
                </Popover>
              </>
            )}
            {note && <span role="status" className={`ml-1 min-w-0 truncate ${note.failed ? 'text-rose-300' : ''}`} title={note.detail}>{note.text}</span>}
            {message.stopped && <span className="ml-1 shrink-0 text-amber-300">Stopped</span>}
            {message.tokensPerSecond && <span className="ml-auto shrink-0 pl-2 opacity-0 transition-opacity group-hover:opacity-100">{message.tokensPerSecond.toFixed(1)} tok/s</span>}
          </div>
        )}
      </div>
    </div>
  )
}
