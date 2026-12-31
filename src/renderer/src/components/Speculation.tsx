import { canDraftFor, isAutoSpeculation } from '@shared/speculation.js'
import type { ModelEntryView } from '@shared/types.js'
import { useServerStore } from '../state/serverStore.js'
import { BUTTON, INPUT, Row } from './page.js'

const WHAT = {
  auto: 'Drafts from repeats in the text while it edits code, and is off in Chat unless a measurement showed that it helps. Off, too, where the context would become shorter than 16,384 tokens.',
  off: 'The model writes every token itself.',
  mtp: 'The model drafts for itself, at no cost in quality. It helps most where the answer repeats what was read.',
  ngram: 'Drafts from repeats in the text so far. It takes about 16 MiB.',
  draft: 'A smaller model with the same tokenizer drafts, and this one checks.'
}

/**
 * Speculative decoding: guess a few tokens cheaply and let the model check
 * them in one pass. Offered as what this model and binary can do, with its
 * gain measured here rather than assumed.
 */
export function Speculation({ model, disabled }: { model: ModelEntryView; disabled: boolean }): React.JSX.Element {
  const draft = useServerStore((s) => s.draft)
  const models = useServerStore((s) => s.models)
  const typed = useServerStore((s) => !s.binary || s.binary.flags.includes('--spec-type'))
  const plan = useServerStore((s) => s.plan)
  const measure = useServerStore((s) => s.speculation)
  const running = useServerStore((s) => Boolean(s.status?.pid))
  const { setDraft, measureSpeculation } = useServerStore.getState()

  const mode = draft.speculative ?? 'auto'
  const drafts = models.filter((m) => m.path !== model.path && !m.error && !m.isProjector && m.fileSize < model.fileSize && canDraftFor(m, model) === null)
  const result = measure.result?.modelPath === model.path && measure.result.mode === mode ? measure.result : null
  const canMeasure = !isAutoSpeculation(mode) && mode !== 'off' && (mode !== 'draft' || Boolean(draft.draftModelPath))
  const gain = (a: number, b: number): string => (b > 0 ? `${a >= b ? '+' : ''}${Math.round(((a - b) / b) * 100)}%` : '')
  const share = (a: number, b: number): string => (b > 0 ? `, ${Math.round((a / b) * 100)}% of the drafts were right` : '')
  const takes = canMeasure && plan && plan.speculationMiB > 0 ? ` It takes about ${Math.round(plan.speculationMiB)} MiB.` : ''

  return (
    <>
      <Row label="Speculative decoding" hint="Guesses ahead, for more speed." title={WHAT[mode] + takes}>
        <select aria-label="Speculative decoding" value={mode} disabled={disabled} onChange={(e) => setDraft({ speculative: e.target.value as typeof mode })} className={INPUT}>
          <option value="auto">Automatic</option>
          <option value="off">Off</option>
          {typed && (model.nextnLayers ?? 0) > 0 && <option value="mtp">Its own drafts (MTP)</option>}
          {typed && <option value="ngram">From repeats (n-gram)</option>}
          <option value="draft" disabled={drafts.length === 0}>A smaller model{drafts.length === 0 ? ' (you have none)' : ''}</option>
        </select>
      </Row>
      {mode === 'draft' && (
        <Row label="Smaller model">
          <select aria-label="Smaller model" value={draft.draftModelPath ?? ''} disabled={disabled} onChange={(e) => setDraft({ draftModelPath: e.target.value || null })} className={`${INPUT} max-w-72`}>
            <option value="">Choose one…</option>
            {drafts.map((m) => <option key={m.path} value={m.path}>{m.fileName}</option>)}
          </select>
        </Row>
      )}
      {canMeasure && (
        <Row
          label="What it brings"
          title={result ? `Code ${result.without.code.toFixed(1)} → ${result.with.code.toFixed(1)} tokens a second${share(result.with.codeAccepted, result.with.codeDrafted)}\nStory ${result.without.prose.toFixed(1)} → ${result.with.prose.toFixed(1)} tokens a second${share(result.with.proseAccepted, result.with.proseDrafted)}\nContext ${result.without.context.toLocaleString()} → ${result.with.context.toLocaleString()} tokens` : undefined}
          hint={
            measure.error ? <span role="alert" className="text-rose-300">{measure.error}</span>
              : measure.running ? <span role="status">Measuring: {measure.step ?? '…'}</span>
                : result ? <span role="status">Code {gain(result.with.code, result.without.code)}, a story {gain(result.with.prose, result.without.prose)}</span>
                  : 'Writes code and a story, with and without.'
          }
        >
          <button type="button" disabled={disabled || running || measure.running} title={running ? 'Stop the model first' : undefined} onClick={() => void measureSpeculation()} className={BUTTON}>Measure</button>
        </Row>
      )}
    </>
  )
}
