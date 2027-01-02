import { replyFileName } from './chatFiles.js'
import type { CodingConversation, JournalEvent } from './coding.js'
import { runSteps } from './codingSteps.js'
import { fileName } from './paths.js'

const words = (text: string): string => text.replace(/\s+/g, ' ').trim()

/**
 * The tasks a search finds, each with the stretch of text that was found, or
 * nothing where its name or its project says it already. As in Chat, every word
 * has to be in it somewhere. Null when nothing is looked for.
 */
export function findTasks(tasks: readonly CodingConversation[], query: string): Map<string, string> | null {
  const looked = words(query.toLowerCase()).split(' ').filter(Boolean)
  if (!looked.length) return null
  const found = new Map<string, string>()
  for (const task of tasks) {
    const name = `${task.title} ${fileName(task.projectRoot)}`.toLowerCase()
    const texts = task.runs.flatMap((run) => [run.task, run.answer])
    const all = [name, ...texts].join('\n').toLowerCase()
    if (!looked.every((word) => all.includes(word))) continue
    const rest = looked.find((word) => !name.includes(word))
    found.set(task.id, rest ? around(texts, rest) : '')
  }
  return found
}

function around(texts: string[], word: string): string {
  for (const original of texts) {
    const lower = original.toLowerCase()
    const at = lower.indexOf(word)
    if (at < 0) continue
    // A letter can become two in lower case, and then the place is not the same in both.
    const text = lower.length === original.length ? original : lower
    const start = Math.max(0, at - 40)
    const end = at + word.length + 80
    return `${start > 0 ? '…' : ''}${words(text.slice(start, end))}${end < text.length ? '…' : ''}`
  }
  return ''
}

/** A task as Markdown: what was asked, what the model did, and what it answered. */
export function taskMarkdown(task: CodingConversation, events: Readonly<Record<string, readonly JournalEvent[]>>): string {
  const began = new Date(task.runs[0]?.startedAt ?? task.updatedAt).toISOString().slice(0, 16).replace('T', ' ')
  const lines = [`# ${words(task.title)}`, '', `*${began} UTC, in ${fileName(task.projectRoot)}, exported from Lowerbeam*`, '']
  for (const run of task.runs) {
    lines.push('## You', '', run.task.trim(), '', `## Model (${run.model})`, '')
    const { steps } = runSteps(events[run.id] ?? [], run.outcome === 'running')
    for (const { says, what, code, more } of steps) lines.push(`- ${says}${what ? ` ${code ? `\`${words(what)}\`` : words(what)}` : ''}${more ? `: ${more}` : ''}`)
    if (steps.length) lines.push('')
    if (run.answer.trim()) lines.push(run.answer.trim(), '')
    if (run.outcome === 'cancelled' || run.outcome === 'timeout') lines.push('*[stopped before the end]*', '')
  }
  return lines.join('\n').replace(/\n{3,}/g, '\n\n').trimEnd() + '\n'
}

export const taskFileName = (task: CodingConversation): string => replyFileName(`# ${words(task.title)}`)
