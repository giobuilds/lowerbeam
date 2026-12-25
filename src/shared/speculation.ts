/** The tokenizer a model was trained with, as its file states it. */
export interface TokenizerId {
  vocabSize: number | null
  tokenizerModel?: string | null
  tokenizerPre?: string | null
}

/**
 * Whether a model can draft for another, or why not: a draft is checked
 * token by token, so the two have to share a tokenizer exactly. Null when
 * they do, as far as their files say.
 */
export function canDraftFor(draft: TokenizerId, target: TokenizerId): string | null {
  if (draft.vocabSize !== null && target.vocabSize !== null && draft.vocabSize !== target.vocabSize) {
    return `its vocabulary has ${draft.vocabSize.toLocaleString()} tokens and the model's ${target.vocabSize.toLocaleString()}`
  }
  if (draft.tokenizerModel && target.tokenizerModel && draft.tokenizerModel !== target.tokenizerModel) return 'it uses a different tokenizer'
  if (draft.tokenizerPre && target.tokenizerPre && draft.tokenizerPre !== target.tokenizerPre) return `it splits text differently (${draft.tokenizerPre}, not ${target.tokenizerPre})`
  return null
}

/** Concrete llama.cpp speculation, once Auto has been resolved. */
export type SpeculativeMode = 'off' | 'mtp' | 'ngram' | 'draft'

/** What the user (or a saved launch) asked for. Absent and `auto` both mean Auto. */
export type SpeculativeSetting = SpeculativeMode | 'auto'

/** Coding edits rewrite files; chat is ordinary prose. */
export type SpeculationTask = 'coding-edit' | 'chat'

/** The context a coding run needs, from the capability record's measurements. */
export const CONTEXT_FLOOR = 16384

/** N-gram lookup's measured VRAM, even though it loads no extra model. */
export const NGRAM_MIB = 16

/** The free memory llama.cpp's own --fit keeps in hand. */
export const FIT_MARGIN_MIB = 1024

export interface SpeculationMeasurement {
  mode: SpeculativeMode
  without: { code: number; prose: number }
  with: { code: number; prose: number }
}

export interface SpeculationChoice {
  mode: SpeculativeMode
  reason: string
}

export interface ResolveSpeculationInput {
  task: SpeculationTask
  setting?: SpeculativeSetting | string | null
  measurement?: SpeculationMeasurement | null
  /** Fitted context without speculation, when the planner could estimate it. */
  contextWithout?: number | null
  /** Fitted context with the candidate speculation, when the planner could estimate it. */
  contextWith?: number | null
}

const CONCRETE: SpeculativeMode[] = ['off', 'mtp', 'ngram', 'draft']

export function isAutoSpeculation(setting?: string | null): boolean {
  return setting == null || setting === '' || setting === 'auto'
}

export function isConcreteSpeculation(setting?: string | null): setting is SpeculativeMode {
  return CONCRETE.includes(setting as SpeculativeMode)
}

/** Coding edit and run rewrite files; inspect and chat do not. */
export function taskForCodingMode(mode: string | null | undefined): SpeculationTask {
  return mode === 'edit' || mode === 'run' ? 'coding-edit' : 'chat'
}

/**
 * Automatic speculation is refused when enabling it would drop the fitted
 * context below the floor coding runs need, and leaving it off would not.
 */
export function refusesForContextShrink(contextWithout?: number | null, contextWith?: number | null): boolean {
  if (contextWithout == null || contextWith == null) return false
  return contextWith < CONTEXT_FLOOR && contextWith < contextWithout
}

function measurementOptsIn(task: SpeculationTask, measurement: SpeculationMeasurement | null | undefined): SpeculativeMode | null {
  if (!measurement || measurement.mode === 'off') return null
  if (task === 'coding-edit') {
    return measurement.with.code > measurement.without.code ? measurement.mode : null
  }
  return measurement.with.prose >= measurement.without.prose ? measurement.mode : null
}

/**
 * The default speculation policy.
 *
 * Auto turns on lightweight n-gram lookup for coding edits, and stays off
 * for prose chat unless a measurement showed that kind of speculation did
 * not slow the story down. An explicit Off, MTP, n-gram or draft choice
 * always wins. Automatic speculation is also refused when it would shrink
 * the fitted context below the coding floor.
 */
export function resolveSpeculation(input: ResolveSpeculationInput): SpeculationChoice {
  const setting = input.setting
  if (!isAutoSpeculation(setting) && isConcreteSpeculation(setting)) {
    return { mode: setting, reason: 'the launch asked for this kind of speculation' }
  }

  const measured = measurementOptsIn(input.task, input.measurement)
  let candidate: SpeculativeMode = 'off'
  let reason = 'speculation stays off for prose chat'
  if (input.task === 'coding-edit') {
    candidate = measured ?? 'ngram'
    reason = measured
      ? `a measurement showed ${measured} faster on a code rewrite`
      : 'coding edits copy long runs of the prompt, which n-gram lookup drafts well'
  } else if (measured) {
    candidate = measured
    reason = `a measurement showed ${measured} did not slow prose`
  }

  if (candidate !== 'off' && refusesForContextShrink(input.contextWithout, input.contextWith)) {
    return {
      mode: 'off',
      reason: `speculation would shrink the fitted context from ${input.contextWithout!.toLocaleString()} to ${input.contextWith!.toLocaleString()}, below ${CONTEXT_FLOOR.toLocaleString()}`
    }
  }
  return { mode: candidate, reason }
}
