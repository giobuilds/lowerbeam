import type { LogLine } from './types.js'

/**
 * Adds the lines that are not shown yet. Every new line asks for the log, so
 * two answers can hold the same lines when the server writes several at once.
 */
export function addLogLines(shown: LogLine[], lastSeq: number, answer: LogLine[], most: number): { logs: LogLine[]; lastSeq: number } {
  const fresh = answer.filter((line) => line.seq > lastSeq)
  if (fresh.length === 0) return { logs: shown, lastSeq }
  return { logs: [...shown, ...fresh].slice(-most), lastSeq: fresh[fresh.length - 1]!.seq }
}
