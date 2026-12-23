/**
 * The capability record: what has been measured on a model, and what that
 * clears it to do.
 *
 * The architecture asks for one and the plan names what goes in it: one
 * recorded configuration per model — file hash, launch, llama.cpp build,
 * context, sampling — and the harness's numbers against it. A model is its
 * file: a different quantisation is a different entry, because the one-bit
 * 27B was broken where the four-bit 9B was not. An entry says per mode
 * whether the model is cleared, refused, or unmeasured, and cites the
 * measurement either way; the interface shows the citation and the main
 * process refuses a mode the record refuses. A file the record does not
 * hold is *unmeasured*, not refused: every mode is offered, labelled as
 * such, and the journal is the only evidence there is.
 */

import type { CodingMode } from './coding.js'
import curated from './capability-record.json'

export type Verdict = 'cleared' | 'refused' | 'unmeasured'

/**
 * How a coding run asks this model to call tools.
 *
 * `native` is the chat template's own tool calling. `text` describes the
 * tools in the prompt and constrains the reply to one fenced call or a
 * final answer, for a model whose template has no tool calling. Absent
 * means native. Nothing here detects which a model needs; a measurement
 * or a person sets it.
 */
export type ToolFormat = 'native' | 'text'

export interface ModeVerdict {
  verdict: Verdict
  /** The measurement this rests on, in one sentence a person can check against the results. */
  evidence: string
}

/** The peak window one request in a family reached, over every measured run: what the cache has to hold. */
export interface ContextNeeded {
  family: string
  runs: number
  median: number
  p90: number
  max: number
}

export interface FamilyResult {
  family: string
  /** Passes over the runs or tasks the family counts in. */
  passed: number
  of: number
  unit: 'runs' | 'tasks'
  note?: string
}

export interface ModelCapability {
  /** The harness's key for the model. */
  key: string
  /** The file name, which is how the interface names a model. */
  name: string
  sha256: string
  bytes: number
  measured: {
    /** ISO date of the clean matrix the record rests on. */
    on: string
    /** llama.cpp build the model was measured under. */
    build: string
    launch: string[]
    context: number
    /** Where the numbers are written up. */
    results: string
  }
  families: FamilyResult[]
  /**
   * The context coding runs needed, from the journals: the peak of prompt
   * plus generation in any one request. The cache is sized by the launch
   * and nothing else, so this is the number a launch has to cover — and
   * the trained length is not it: 262,144 tokens for the 9B is 8 GB of
   * cache for headroom no task has used.
   */
  contextNeeded: ContextNeeded[]
  /** The context that covered every measured coding run, and that the verdicts were measured at. */
  codingContext: number
  modes: Record<CodingMode, ModeVerdict>
  /**
   * How coding runs call tools with this model. Absent means native, which
   * is what every measured model here was measured with.
   */
  toolFormat?: ToolFormat
  /** Limits the measurements found that no mode verdict captures. */
  limits: string[]
  /**
   * Present on an entry the app measured itself, on this machine, from the
   * short task set it ships with: one run of each task, so the verdicts are
   * indicative, not the curated record's. Absent on a curated entry.
   */
  indicative?: {
    corpus: string
    tasks: MeasuredTask[]
  }
}

/** One task of an in-app measurement, as the entry keeps it. */
export interface MeasuredTask {
  id: string
  family: string
  passed: boolean
  /** Why it failed, or what it showed, in a few words. */
  note: string
  rounds: number
  ms: number
  /** The largest window one request reached: prompt and generation together. */
  peakContext: number
}

/** Where an in-app measurement stands, for the coding tab. */
export interface MeasureProgress {
  state: 'running' | 'done' | 'cancelled' | 'error'
  sha256: string
  model: string
  /** Tasks finished so far, of `total`. */
  done: number
  total: number
  /** The task running now, while running. */
  current: { id: string; family: string } | null
  tasks: MeasuredTask[]
  startedAt: number
  error: string | null
}

/** What the coding tab is told about the model that is loaded. */
export type CapabilityStatus =
  | { state: 'none' }
  | {
      state: 'measured'
      path: string
      bytes: number
      sha256: string
      record: ModelCapability
      /** The context each slot of the running server has, so a launch the record never measured can be said so. */
      contextPerSlot?: number | null
    }
  | { state: 'unmeasured'; path: string; bytes: number; sha256: string }

/**
 * The curated record. The JSON is shared with the Rust backend, which
 * enforces it when a run starts, so the two can never disagree.
 */
export const CAPABILITY_RECORD = curated as ModelCapability[]

/** Native unless the record says this model needs the text format. */
export function toolFormatOf(record: ModelCapability | null | undefined): ToolFormat {
  return record?.toolFormat === 'text' ? 'text' : 'native'
}

export function capabilityFor(sha256: string): ModelCapability | null {
  return CAPABILITY_RECORD.find((m) => m.sha256 === sha256) ?? null
}

/** Whether an entry is the app's own short measurement rather than the curated record. */
export function isIndicative(record: ModelCapability): boolean {
  return record.indicative !== undefined
}

const UNMEASURED: ModeVerdict = {
  verdict: 'unmeasured',
  evidence: 'No record for this file: nothing has been measured on it. The journal of each run is the only evidence there is.'
}
const NO_MODEL: ModeVerdict = { verdict: 'unmeasured', evidence: 'No model is loaded.' }

/**
 * What a launch has to cover for coding runs on this model, in words: the
 * largest family's p90 and max, over how many runs, and the context the
 * record was measured at. Null when nothing was measured.
 */
export function contextAdvice(record: ModelCapability): { needed: number; max: number; runs: number; family: string; measuredAt: number } | null {
  const largest = [...record.contextNeeded].sort((a, b) => b.p90 - a.p90)[0]
  if (!largest) return null
  return { needed: largest.p90, max: largest.max, runs: record.contextNeeded.reduce((n, c) => n + c.runs, 0), family: largest.family, measuredAt: record.measured.context }
}

/** The verdict for a mode from what is known about the loaded model. Only `refused` stops a run. */
export function verdictFor(status: CapabilityStatus | null, mode: CodingMode): ModeVerdict {
  if (!status || status.state === 'none') return NO_MODEL
  if (status.state === 'unmeasured') return UNMEASURED
  return status.record.modes[mode]
}
