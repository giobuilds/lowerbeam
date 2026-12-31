/**
 * The record of a coding run.
 *
 * Every event a run produces is appended here before its side effect, with a
 * run id, a sequence number and a timestamp, so the interface can reconnect
 * without inventing state, a crash leaves an honest trail, and a compaction
 * record can be checked against what actually happened rather than against
 * what the model says happened.
 *
 * Versioned from the start: the journal outlives whichever engine wrote it.
 */

import type { McpSandbox } from './types.js'

export const JOURNAL_VERSION = 1

interface Base {
  v: typeof JOURNAL_VERSION
  run: string
  seq: number
  /** ms since epoch */
  ts: number
}

export interface TokenCount {
  promptTokens: number
  predictedTokens: number
  /** The prefix the server already held; with the other two, the window's occupancy. */
  cacheTokens?: number
}

/** The run waits for the person before a call to an MCP server. */
export interface ApprovalAsked extends Base {
  type: 'approval.asked'
  /** The question's number in this run; the answer names it. */
  approval: number
  callId: string
  /** The server, as the person named it. */
  server: string
  /** It is on the web, and not a program on this computer. */
  web: boolean
  /** What a server in the sandbox can reach besides the run's own files. */
  sandbox?: McpSandbox | null
  tool: string
  /** What the server says the tool does. */
  about: string
  args: Record<string, unknown>
}

/** The question a run is waiting on. */
export function waitingFor(run: Pick<CodingRunSummary, 'outcome'>, events: readonly JournalEvent[]): ApprovalAsked | null {
  if (run.outcome !== 'running') return null
  for (let at = events.length - 1; at >= 0; at -= 1) {
    const event = events[at]!
    if (event.type === 'approval.answered') return null
    if (event.type === 'approval.asked') return event
  }
  return null
}

/** What kind of server a question is about, and what a call to it could reach. */
export function askedWhere({ web, sandbox }: Pick<ApprovalAsked, 'web' | 'sandbox'>): string {
  if (web) return 'an online service'
  if (!sandbox) return 'a program on this computer that runs outside the sandbox'
  const changes = sandbox.folders.filter((folder) => folder.write).map((folder) => folder.path)
  const can = [...(sandbox.internet ? ['reach the internet'] : []), ...(changes.length > 0 ? [`change ${changes.join(', ')}`] : [])]
  return `a program in the sandbox that can ${can.join(' and ')}`
}

/** What a call sends, as text. A value named like a secret is not put on the screen. */
export function shownArgs(args: Record<string, unknown>): Array<[string, string]> {
  return Object.entries(args).map(([name, value]) => {
    if (/token|secret|passw|api[-_]?key|credential/i.test(name)) return [name, '(hidden: it looks like a secret)']
    return [name, typeof value === 'string' ? value : JSON.stringify(value, null, 2)]
  })
}

export type JournalEvent =
  | (Base & {
      type: 'run.started'
      task: string
      model: string
      grantRoot: string
      projectRoot?: string
      conversationId?: string
      /** Actual per-slot context at the start; absent on legacy journals. */
      contextWindow?: number | null
      snapshotEnabled?: boolean
      mode?: CodingMode
      /** What the run may reach beyond the project, when anything. Absent means the defaults. */
      grant?: GrantTerms
    })
  | (Base & {
      /**
       * The project's notes for agents (AGENTS.md and the like), given ahead
       * of the task as facts. Which files, how long, and whether one was cut.
       */
      type: 'project.facts'
      files: Array<{ path: string; chars: number; truncated: boolean }>
      /** Characters of the framed notes as sent. */
      chars: number
    })
  | (Base & {
      type: 'model.request'
      round: number
      turns: number
      tools: string[]
      /** Older tool results sent as their first line only, to stay inside the window. */
      folded?: number
    })
  | (Base & {
      type: 'model.response'
      round: number
      contentChars: number
      /**
       * What the model said in prose alongside its tool calls, bounded. Kept
       * because it is the only thing in a coding run the model says in its
       * own words, and a record that carries it has to be checkable against
       * the journal like everything else.
       */
      say?: string
      reasoningChars: number
      toolCalls: number
      usage: TokenCount | null
      finishReason: string | null
      ms: number
    })
  | (Base & {
      type: 'tool.call'
      callId: string
      name: string
      args: Record<string, unknown>
    })
  | ApprovalAsked
  | (Base & {
      /** An MCP server the run was to have did not start. The run goes on without it. */
      type: 'server.failed'
      server: string
      why: string
    })
  | (Base & {
      /** What the person said. Absent when the run was stopped instead. */
      type: 'approval.answered'
      approval: number
      allowed: boolean
    })
  | (Base & {
      type: 'tool.result'
      callId: string
      ok: boolean
      /** The call asked for something outside the grant and was refused. */
      denied: boolean
      summary: string
      chars: number
    })
  | (Base & {
      /** A command the run executed in the sandbox. Full output is an artifact; this is the account of it. */
      type: 'command.finished'
      command: string
      exitCode: number | null
      ms: number
      timedOut: boolean
      /** Bytes of output kept, and whether more was dropped. */
      outputBytes: number
      truncated: boolean
    })
  | (Base & {
      /**
       * The working set was rebuilt from the record: everything before the
       * newest round replaced by these notes, projected from the journal up
       * to `throughSeq` with no model involved.
       */
      type: 'checkpoint'
      throughSeq: number
      record: Checkpoint
      /** What made it happen: the window filling, or the server refusing a request that overflowed it. */
      reason: 'window' | 'overflow'
      /** The window's occupancy as last measured before the rebuild, when known. */
      occupancy: number | null
      /** Characters of prose the notes render to. */
      chars: number
      /** The run's round limit after this compaction: re-reading costs rounds, and they are given back. */
      roundsAllowed?: number
    })
  | (Base & {
      /**
       * A write run reached the middle of its rounds without changing a
       * file, and was told so once: what the record shows it has read,
       * searched and run, and that the task is a change. Projected from the
       * journal like the notes, so the claim is checkable the same way.
       */
      type: 'reminder'
      /** The round the reminder precedes. */
      round: number
      throughSeq: number
      record: Checkpoint
      /** Characters of prose the reminder renders to. */
      chars: number
    })
  | (Base & {
      /**
       * The run's changes written into the project, after the run: each file
       * with the hash of what was written (null for a file removed), and each
       * one left alone with the reason. Applying again adds another.
       */
      type: 'applied'
      files: Array<{ path: string; sha256: string | null }>
      conflicts: Array<{ path: string; reason: string }>
      /** The commit the apply made, when it was asked to make one. */
      commit?: { sha: string; branch: string | null }
    })
  | (Base & {
      /** An apply taken back: the files restored, and any that could not be. */
      type: 'undone'
      files: string[]
      conflicts: Array<{ path: string; reason: string }>
      /** Commits an apply made that this undo reverted, with a revert commit each. */
      reverted?: string[]
    })
  | (Base & {
      /**
       * The run called the same tool again, hit the same error, or wrote
       * the same text. A nudge is a note to the model. A stop ends the run.
       */
      type: 'repeat_guard'
      action: 'nudge' | 'stop'
      rule: 'same_call' | 'same_error' | 'same_text'
      key: string
      count: number
    })
  | (Base & {
      /**
       * The model said it was done, and the commands it ran do not show it.
       * It was told and went on, or the answer says so.
       */
      type: 'work_check'
      problem: string
      told: boolean
    })
  | (Base & {
      /** The model is currently being asked to produce a checked snapshot. */
      type: 'snapshot.started'
      trigger: 'occupancy' | 'overflow' | 'asked'
    })
  | (Base & {
      /**
       * A snapshot was accepted in place of older turns, or refused. A
       * refusal keeps the previous record.
       */
      type: 'snapshot'
      accepted: boolean
      reason: string | null
      /** The text the model was given in their place. Absent when refused, and in runs from before it was kept. */
      summary?: string
      /** How many messages it stands for. */
      replaced?: number
    })
  | (Base & {
      type: 'run.finished'
      outcome: RunOutcome
      answer: string
      rounds: number
      ms: number
      tokens: TokenCount
      /** Tool calls refused for reaching outside the grant. */
      denials: number
    })

export type RunOutcome =
  /** The model stopped calling tools and gave an answer. */
  | 'answered'
  /** The model used every round without answering. */
  | 'rounds'
  | 'timeout'
  | 'cancelled'
  | 'error'
  /** The same tool call and result came back three times. */
  | 'repeating'
  /** The same error came back three times in a row. */
  | 'repeating_error'
  /** The same stretch of prose came back three times. */
  | 'repeating_text'
  /** A text-mode reply was not a tool call or a final answer, twice. */
  | 'bad_tool_format'

/**
 * What a run may do. `inspect` is list, search and read inside the project.
 * `edit` adds write_file and edit_file — against an isolated copy of the
 * project, never the project itself; the person applies the result. `run`
 * adds run_command: commands in that copy, inside a sandbox with no network,
 * which is how the model gets to run the tests on its own change.
 */
export type CodingMode = 'inspect' | 'edit' | 'run'

/**
 * The terms of a run's grant beyond the mode: what else it may reach.
 *
 * Additional access is a visible change to the run's grant, set before the
 * run starts, recorded in its journal and enforced by the grant and the
 * sandbox — never an approval button that turns a scoped job into host
 * execution. Each term is off unless the person turns it on for a run, and
 * a term the machine cannot honour stays unavailable.
 */
export interface GrantTerms {
  /** Directories outside the project the run may read, never write. Resolved and checked like the root. */
  alsoRead: string[]
  /** Commands in the sandbox may reach the network. */
  network: boolean
  /**
   * Commands may install dependencies: writes to node_modules land in the
   * copy, on top of the project's tree, which is never written. An install
   * usually needs the network as well.
   */
  install: boolean
}

export const DEFAULT_TERMS: GrantTerms = { alsoRead: [], network: false, install: false }

export function sameTerms(a: GrantTerms, b: GrantTerms): boolean {
  return a.network === b.network && a.install === b.install && a.alsoRead.length === b.alsoRead.length && a.alsoRead.every((d, i) => d === b.alsoRead[i])
}

/** The terms as a sentence or two, for the run's header and the model's instructions. Empty when nothing beyond the mode is granted. */
export function describeTerms(terms: GrantTerms, mode: CodingMode): string {
  const parts: string[] = []
  if (terms.alsoRead.length) parts.push(`You may also read, but not change, ${terms.alsoRead.map((d) => `\`${d}\``).join(' and ')}; refer to files there by their full path.`)
  if (mode === 'run') {
    if (terms.network) parts.push('Commands may use the network.')
    if (terms.install) parts.push('Commands may install dependencies into the copy, on top of what the project already has; the project\u2019s own dependency tree is not changed.')
  }
  return parts.join(' ')
}

/** `symlink`: a link the run made or changed. Shown by its text, never followed, never applied. */
export type ChangeKind = 'created' | 'modified' | 'deleted' | 'symlink'

export interface FileChange {
  path: string
  kind: ChangeKind
  /** A unified diff against the baseline, or '(binary)'. Empty for a deletion; the link's text for a symlink. */
  diff: string
}

export interface ChangeSet {
  files: FileChange[]
  /** When the baseline was taken, so "since the run began" has a time. */
  baselineAt: number
  /** Some of these are in the project and undo has a record of them, also when others were left alone. */
  canUndo: boolean
}

export interface ApplyResult {
  applied: string[]
  /** Files left alone, and why. Nothing is merged and nothing is guessed. */
  conflicts: Array<{ path: string; reason: string }>
  /** When the apply was asked to commit: the commit made, or why there is none. Undo: the commits reverted. */
  commit?: { sha: string; branch: string | null; /** Applied, but not in the commit: git ignores them. */ ignored?: string[] } | { error: string }
  reverted?: string[]
}

/** How to apply: as plain file writes, or as a commit, optionally on a new branch. */
export interface ApplyOptions {
  commit?: { message: string; branch?: string }
}

/** The project's git, as the Changes panel shows it. */
export interface GitState {
  repo: boolean
  /** The repository's top folder, which may be above the project. */
  top: string | null
  branch: string | null
  /** Short hash of HEAD; null in a repository with no commit yet. */
  head: string | null
  /** Tracked files with uncommitted changes, and untracked files. */
  changed: number
  untracked: number
}

/** What the interface needs to list runs and show one, without the whole journal. */
export interface CodingRunSummary {
  id: string
  /** Legacy runs without this field are their own conversation. */
  conversationId?: string
  task: string
  projectRoot: string
  mode: CodingMode
  /** Set once an edit run's changes have been applied to the project. */
  appliedAt: number | null
  model: string
  startedAt: number
  finishedAt: number | null
  outcome: RunOutcome | 'running'
  answer: string
  rounds: number
  denials: number
  /** The terms the run had beyond its mode. */
  grant: GrantTerms
  /** Credentials in what the box lends from outside the copy, masked inside it. Run mode only; absent when none. */
  masked?: string[]
}

/** Legacy run journals remain individually readable. */
export function conversationId(run: CodingRunSummary): string {
  return run.conversationId ?? run.id
}

export interface CodingConversation {
  id: string
  projectRoot: string
  title: string
  runs: CodingRunSummary[]
  updatedAt: number
}

/** Project conversations project the durable run list, not a second record. */
export function groupCodingConversations(runs: CodingRunSummary[]): CodingConversation[] {
  const groups = new Map<string, CodingConversation>()
  for (const run of [...runs].sort((a, b) => a.startedAt - b.startedAt || a.id.localeCompare(b.id))) {
    const id = conversationId(run)
    const group = groups.get(id)
    if (group) {
      group.runs.push(run)
      group.updatedAt = run.startedAt
    } else {
      groups.set(id, { id, projectRoot: run.projectRoot, title: run.task, runs: [run], updatedAt: run.startedAt })
    }
  }
  return [...groups.values()].sort((a, b) => b.updatedAt - a.updatedAt)
}

/**
 * `coding:start` on the wire. The page receives `run` only. The preload keeps
 * `identity` and attaches it to later requests about this run.
 */
export interface CodingRunTicket {
  run: CodingRunSummary
  identity: string
}

/**
 * `coding:list` on the wire. `identities` is keyed by run id. It is not part
 * of a run summary and is not given to the page.
 */
export interface CodingRunList {
  runs: CodingRunSummary[]
  lastProject: string | null
  identities: Record<string, string>
}

export interface CodingStartRequest {
  projectRoot: string
  conversationId?: string
  task: string
  mode: CodingMode
  /** Which of the server's models runs it, by the name requests give it; the only one, when absent. */
  model?: string
  grant?: GrantTerms
  /** A repo map with the task, and the tool. Off unless the Coding tab asks. */
  repoMap?: boolean
  repoMapTool?: boolean
  /** Checked snapshot compaction, and the shares of the window it uses. Off unless asked. */
  snapshot?: boolean
  snapshotTriggerShare?: number
  snapshotKeepShare?: number
}

/** What a tool hands back to the loop. Text is what the model sees; the rest is for the journal. */
export interface AgentToolResult {
  ok: boolean
  denied?: boolean
  content: string
}

/**
 * What a coding run knows about itself once its older turns are gone: a
 * projection of the journal, not a summary by the model. Facts (the task) stay
 * verbatim in the prompt and are not repeated here; this is the state —
 * what was read, what changed, what ran, and whether the change was checked.
 * Every entry names something the journal records, which is what makes it
 * checkable.
 */
export interface Checkpoint {
  /** The last journal sequence the record covers, inclusive. */
  throughSeq: number
  rounds: number
  /** Files read, in order of first reading, with the last range shown. */
  read: Array<{ path: string; range: string | null }>
  /** Searches made, with the first line of what came back. */
  searched: Array<{ query: string; result: string }>
  /** Files the run has changed in its copy, by successful edit or write. State: reflects the record, not memory. */
  changed: Array<{ path: string; how: 'edited' | 'created' | 'overwrote'; times: number }>
  /** Commands run, oldest first. */
  commands: Array<{ command: string; exitCode: number | null; timedOut: boolean }>
  /**
   * Whether the change has been checked: `passed`/`failed` is the last command
   * run after the last edit; `stale` means commands ran but none since the
   * last edit; `none` means nothing has been run.
   */
  verification: { status: 'none' | 'passed' | 'failed' | 'stale'; command: string | null }
  /** The most recent refused or failed tool calls, oldest first. */
  problems: string[]
  /**
   * Transient: what the model last said it was doing, in its own words, and
   * the round it said it on. Replaced at every checkpoint, never accumulated.
   */
  intent: { round: number; text: string } | null
}
