import type { JournalEvent, TokenCount } from './coding.js'

/** Read the latest measured round, not the sum of every prompt sent to the model. */
export interface CodingContextReading {
  window: number | null
  latest: TokenCount | null
  /** About how many tokens tool results have added since, which the next request will hold. */
  added: number
  input: number
  output: number
  reportedRounds: number
  missingRounds: number
  compacting: boolean
  compacted: number
  refused: number
  lastSnapshot: 'accepted' | 'refused' | null
  lastSnapshotReason: string | null
  beforeCompaction: boolean
  snapshotEnabled: boolean | null
}

const token = (n: unknown): n is number => typeof n === 'number' && Number.isFinite(n) && n >= 0

/** Characters to a token, as the run itself reckons when it decides to compact (`run_loop` in coding.rs). */
const CHARS_PER_TOKEN = 3

/** A projection of one run's durable events; old journals remain readable.
 * Missing usage is not a zero-token reading. Snapshots do not provide a
 * new context size until the next model response reports one.
 */
export function codingContext(events: readonly JournalEvent[]): CodingContextReading {
  const view: CodingContextReading = {
    window: null, latest: null, added: 0, input: 0, output: 0, reportedRounds: 0, missingRounds: 0,
    compacting: false, compacted: 0, refused: 0, lastSnapshot: null, lastSnapshotReason: null,
    beforeCompaction: false, snapshotEnabled: null
  }
  let chars = 0
  const bySeq = new Map(events.map((event) => [event.seq, event]))
  for (const event of [...bySeq.values()].sort((a, b) => a.seq - b.seq)) {
    switch (event.type) {
      case 'run.started':
        view.window = token(event.contextWindow) && event.contextWindow > 0 ? event.contextWindow : null
        view.snapshotEnabled = typeof event.snapshotEnabled === 'boolean' ? event.snapshotEnabled : null
        break
      case 'model.response':
        if (event.usage && token(event.usage.promptTokens) && token(event.usage.predictedTokens)) {
          view.latest = event.usage
          chars = 0
          view.input += event.usage.promptTokens
          view.output += event.usage.predictedTokens
          view.reportedRounds++
          view.beforeCompaction = false
        } else view.missingRounds++
        break
      case 'tool.result':
        if (token(event.chars)) chars += event.chars
        break
      case 'snapshot.started':
        view.compacting = true
        break
      case 'snapshot':
        view.compacting = false
        view.lastSnapshot = event.accepted ? 'accepted' : 'refused'
        view.lastSnapshotReason = event.reason
        if (event.accepted) {
          view.compacted++
          chars = 0
          view.beforeCompaction = view.latest !== null
        } else view.refused++
        break
      case 'run.finished':
        view.compacting = false
        break
    }
  }
  view.added = view.latest ? Math.ceil(chars / CHARS_PER_TOKEN) : 0
  return view
}

/** Whether a press of *Compact now* still waits: it was made after event `askedAt`, and no compaction has started since. */
export function compactWaits(events: readonly JournalEvent[], askedAt: number | undefined): boolean {
  return askedAt !== undefined && !events.some((event) => event.type === 'snapshot.started' && event.seq > askedAt)
}

export function compactTokens(n: number): string {
  return n >= 1000 ? `${(n / 1000).toFixed(n >= 10000 ? 0 : 1)}k` : String(n)
}
