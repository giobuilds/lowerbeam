import type { FileChange, JournalEvent } from './coding.js'

/**
 * A run's journal, as what the model did. The journal has a line for every
 * request, result and time; a person wants to know which files were read and
 * changed, what was run and how it ended, and what was not allowed.
 */
export interface Step {
  seq: number
  icon: 'folder' | 'file' | 'search' | 'pen' | 'tools' | 'models' | 'summarise' | 'flag' | 'check' | 'globe' | 'sum' | 'clock'
  says: string
  what?: string
  /** `what` is a path or a command, not words. */
  code?: boolean
  /** What came of it, when that is more than that it was done. */
  more?: string
  tone?: 'bad' | 'ask'
  /** The rest of it, for whoever points at the step. */
  title?: string
}

type Words = [icon: Step['icon'], done: string, todo: string, doing: string]

const TOOLS: Record<string, Words> = {
  list_files: ['folder', 'Listed', 'List', 'Listing'],
  read: ['file', 'Read', 'Read', 'Reading'],
  search: ['search', 'Searched for', 'Search for', 'Searching for'],
  edit_file: ['pen', 'Edited', 'Edit', 'Editing'],
  write_file: ['pen', 'Wrote', 'Write', 'Writing'],
  run_command: ['tools', 'Ran', 'Run', 'Running'],
  repo_map: ['models', 'Mapped the project', 'Map the project', 'Mapping the project'],
  library_docs: ['summarise', 'Looked up', 'Look up', 'Looking up']
}
const OTHER: Words = ['tools', 'Used', 'Use', 'Using']

const text = (value: unknown): string => (typeof value === 'string' ? value.trim() : '')
const files = (n: number): string => `${n} file${n === 1 ? '' : 's'}`

/** What a call is about: the file, the words looked for, the command. */
function about(name: string, args: Record<string, unknown>): Pick<Step, 'what' | 'code'> {
  const path = text(args.path)
  switch (name) {
    case 'list_files':
      return path && path !== '.' ? { what: path, code: true } : { what: 'the project' }
    case 'read':
    case 'edit_file':
    case 'write_file':
      return { what: path, code: true }
    case 'search':
      return { what: `“${text(args.query)}”${path && path !== '.' ? ` in ${path}` : ''}` }
    case 'run_command':
      return { what: text(args.command), code: true }
    case 'library_docs':
      return { what: [text(args.library), text(args.query)].filter(Boolean).join(': ') }
    case 'repo_map':
      return {}
  }
  // A tool of an MCP server: the server's name in lower case, and the tool's.
  const [server, ...tool] = name.split('__')
  return { what: tool.length ? `${tool.join('__')} on ${server}` : name }
}

export function firstSentence(text: string): string {
  return (/^.+?\.(?=\s+[A-Z])/s.exec(text)?.[0] ?? text).replace(/\.$/, '')
}

/** Why it was not done. What comes after the first sentence tells the model what to do instead. */
function reason(summary: string, what = ''): string {
  return firstSentence(summary).replace(`: ${what}`, '')
}

/** Every step that is over, and the one the run is at while it goes on. */
export function runSteps(events: readonly JournalEvent[], running: boolean): { steps: Step[]; now: Step | null } {
  const steps: Step[] = []
  interface Call { step: Step; words: Words; over: boolean; ended?: boolean }
  const calls = new Map<string, Call>()
  let last: Call | null = null
  let now: Step | null = null
  const note = (seq: number, icon: Step['icon'], says: string, more: Partial<Step> = {}): void => void steps.push({ seq, icon, says, ...more })

  for (const e of events) {
    switch (e.type) {
      case 'project.facts':
        note(e.seq, 'file', 'Read', { what: e.files.map((f) => f.path).join(', '), code: true, title: 'Notes about the project, for the model' })
        break
      case 'server.failed':
        note(e.seq, 'flag', `${e.server} did not start`, { tone: 'ask', title: e.why })
        break
      case 'model.request':
        now = { seq: e.seq, icon: 'models', says: 'Thinking…' }
        break
      case 'tool.call': {
        const words = TOOLS[e.name] ?? OTHER
        last = { step: { seq: e.seq, icon: words[0], says: words[1], ...about(e.name, e.args) }, words, over: false }
        calls.set(e.callId, last)
        steps.push(last.step)
        break
      }
      case 'approval.asked': {
        const call = calls.get(e.callId)
        if (call) call.step.what = `${e.tool} on ${e.server}`
        break
      }
      case 'approval.answered':
        if (!e.allowed && last) Object.assign(last.step, { says: last.words[2], more: 'you did not allow it', tone: 'ask' })
        break
      case 'command.finished':
        if (!last) break
        last.ended = true
        last.step.title = `${(e.ms / 1000).toFixed(1)} s`
        if (e.timedOut) Object.assign(last.step, { more: 'took too long', tone: 'bad' })
        else if (e.exitCode !== 0) Object.assign(last.step, { more: `exit ${e.exitCode ?? '?'}`, tone: 'bad' })
        break
      case 'tool.result': {
        const call = calls.get(e.callId)
        if (!call) break
        call.over = true
        // A command says how it ended itself, and a person knows what they refused.
        if (call.ended || call.step.more) break
        if (e.ok) call.step.title = e.summary
        else Object.assign(call.step, { says: call.words[2], more: reason(e.summary, call.step.what), tone: e.denied ? 'ask' : 'bad', title: e.summary })
        break
      }
      case 'checkpoint':
        note(e.seq, 'summarise', 'Earlier messages replaced by notes')
        break
      case 'reminder':
        note(e.seq, 'flag', 'Reminded it that nothing has changed yet', { tone: 'ask' })
        break
      case 'repeat_guard':
        note(e.seq, 'flag', e.action === 'stop' ? 'Stopped it: it repeated itself' : 'Told it that it repeats itself', { tone: 'ask' })
        break
      case 'work_check':
        note(e.seq, 'flag', e.told ? 'Told it that it is not done' : 'Not confirmed', { more: e.problem, tone: 'ask', title: e.problem })
        break
      case 'applied':
      case 'undone': {
        const left = e.conflicts.length
        note(e.seq, 'check', `${e.type === 'applied' ? 'Applied' : 'Undid'} ${files(e.files.length)}`, {
          ...(left ? { more: `${files(left)} left alone`, tone: 'ask', title: e.conflicts.map((c) => `${c.path}: ${c.reason}`).join('\n') } : {})
        })
        break
      }
    }
  }

  const open = [...calls.values()].filter((call) => !call.over)
  if (!running) {
    // Cut off in the middle: it was asked for, and is not known to be done.
    for (const call of open) if (!call.ended && !call.step.more) Object.assign(call.step, { says: call.words[2], more: 'stopped' })
    return { steps, now: null }
  }
  const current = open.at(-1)
  return {
    steps: steps.filter((step) => step !== current?.step),
    now: current ? { ...current.step, says: current.words[3] } : now ?? { seq: 0, icon: 'models', says: 'Starting…' }
  }
}

/** A diff without the lines that name the file, and how much of it is new and gone. */
export function readDiff(change: FileChange): { lines: string[]; added: number; removed: number } {
  const all = change.diff.replace(/\n$/, '').split('\n')
  const start = all.findIndex((line) => line.startsWith('@@'))
  if (start < 0) return { lines: change.diff ? all : [], added: 0, removed: 0 }
  const lines = all.slice(start)
  return {
    lines,
    added: lines.filter((line) => line.startsWith('+')).length,
    removed: lines.filter((line) => line.startsWith('-')).length
  }
}
