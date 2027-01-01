import { useEffect, useState } from 'react'
import type { ChatSettingsView, PromptPreset } from '@shared/types.js'
import { DEFAULT_OUTPUT, outputConstraint, type OutputMode } from '@shared/structuredOutput.js'
import { activeConversation, useChatStore } from '../state/chatStore.js'
import { ChatTools } from './ChatTools.js'
import { Choice, Fold, IconButton, INPUT, LINK, Section } from './page.js'

const AREA = 'block w-full resize-y rounded-md border border-field bg-ink px-2.5 py-2 text-[13px] text-text outline-none focus:border-accent'

/**
 * How this chat answers. It is kept with the chat rather than for the app, so
 * that an old one goes on as it was.
 */
export function ChatSettings({ onConfigureTools }: { onConfigureTools: () => void }): React.JSX.Element | null {
  const active = useChatStore(activeConversation)
  const setSystemPrompt = useChatStore((s) => s.setSystemPrompt)
  if (!active) return null
  return (
    <div role="region" aria-label="Settings of this chat" className="max-h-[70%] min-h-0 shrink-0 overflow-y-auto border-b border-edge bg-column px-4 pb-4 pt-2 [scrollbar-gutter:stable_both-edges]">
      <div className="mx-auto flex max-w-3xl flex-col gap-3">
        <ChatTools onConfigure={onConfigureTools} />
        <Section title="System prompt" aside={<Presets current={active.systemPrompt} onApply={(text) => void setSystemPrompt(text)} />}>
          <textarea aria-label="System prompt" value={active.systemPrompt} onChange={(e) => void setSystemPrompt(e.target.value)} rows={2} placeholder="What to keep to in the whole chat" className={AREA} />
        </Section>
        <Fold key={active.id} title="Advanced">
          <OutputFormat />
          <Sampling />
        </Fold>
      </div>
    </div>
  )
}

/** Saved system prompts, which every chat can use. */
function Presets({ current, onApply }: { current: string; onApply: (text: string) => void }): React.JSX.Element {
  const [presets, setPresets] = useState<PromptPreset[]>([])
  /** The name being typed, while one is saved. */
  const [name, setName] = useState<string | null>(null)
  useEffect(() => {
    void window.llama.presets.list().then(setPresets)
  }, [])
  const applied = presets.find((p) => p.text === current && current.trim() !== '')
  const save = async (list: PromptPreset[]): Promise<void> => setPresets(await window.llama.presets.save(list))

  if (name !== null) {
    return (
      <input
        autoFocus
        aria-label="Name of the preset"
        value={name}
        onChange={(e) => setName(e.target.value)}
        onBlur={() => setName(null)}
        onKeyDown={(e) => {
          if (e.key === 'Escape') setName(null)
          if (e.key === 'Enter' && name.trim()) {
            void save([...presets.filter((p) => p.name !== name.trim()), { id: crypto.randomUUID(), name: name.trim(), text: current }])
            setName(null)
          }
        }}
        placeholder="Name, then Enter"
        className={`${INPUT} w-44`}
      />
    )
  }
  return (
    <>
      {current.trim() && !applied && <button type="button" onClick={() => setName('')} className={LINK}>Save as preset</button>}
      {applied && <IconButton icon="trash" danger label={`Delete the preset ${applied.name}`} onClick={() => void save(presets.filter((p) => p.id !== applied.id))} />}
      {presets.length > 0 && (
        <select
          aria-label="Presets"
          value={applied?.id ?? ''}
          onChange={(e) => {
            const preset = presets.find((p) => p.id === e.target.value)
            if (preset) onApply(preset.text)
          }}
          className={`${INPUT} max-w-48`}
        >
          {!applied && <option value="">Presets</option>}
          {presets.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
      )}
    </>
  )
}

const FORMATS: [OutputMode, string, string][] = [
  ['text', 'Text', 'Whatever the model writes'],
  ['json', 'JSON', 'JSON that matches a schema'],
  ['grammar', 'Grammar', 'Text that matches a grammar (GBNF)']
]
const SCHEMA_EXAMPLE = '{\n  "type": "object",\n  "properties": { "answer": { "type": "string" }, "confidence": { "type": "number" } },\n  "required": ["answer"]\n}'
const GRAMMAR_EXAMPLE = 'root ::= "yes" | "no"'

/** What replies must be. Checked as it is typed, and again before anything is sent. */
function OutputFormat(): React.JSX.Element | null {
  const saved = useChatStore((s) => activeConversation(s)?.output)
  const setOutput = useChatStore((s) => s.setOutput)
  const output = { ...DEFAULT_OUTPUT, ...saved }
  const json = output.mode === 'json'
  const text = json ? output.schema : output.grammar
  const check = outputConstraint(output)
  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-3 text-[13px]">
        <span className="flex-1 font-medium">Replies</span>
        <Choice label="Replies" value={output.mode} options={FORMATS} onChange={(mode) => void setOutput({ mode })} />
      </div>
      {output.mode !== 'text' && (
        <>
          <textarea
            aria-label={json ? 'Schema' : 'Grammar'}
            value={text}
            onChange={(e) => void setOutput(json ? { schema: e.target.value } : { grammar: e.target.value })}
            rows={5}
            spellCheck={false}
            placeholder={json ? SCHEMA_EXAMPLE : GRAMMAR_EXAMPLE}
            className={`${AREA} font-mono`}
          />
          {!check.ok && text.trim() && <p role="status" className="text-xs text-rose-300">{check.error}</p>}
        </>
      )}
    </div>
  )
}

type Knob = [key: Exclude<keyof ChatSettingsView, 'maxTokens'>, label: string, does: string, min: number, max: number, step: number]
const KNOBS: Knob[] = [
  ['temperature', 'Temperature', 'Higher is more varied, lower is more predictable', 0, 2, 0.05],
  ['topP', 'Top-p', 'Picks from the likeliest words that together make up this share', 0, 1, 0.01],
  ['minP', 'Min-p', 'Leaves out words that are less likely than this share of the likeliest', 0, 1, 0.01],
  ['topK', 'Top-k', 'Picks from this many of the likeliest words. 0 is all of them', 0, 200, 1],
  ['repeatPenalty', 'Repeat penalty', 'Higher repeats less. 1 is off', 1, 2, 0.01]
]

function Sampling(): React.JSX.Element | null {
  const settings = useChatStore((s) => activeConversation(s)?.settings)
  const setSettings = useChatStore((s) => s.setSettings)
  if (!settings) return null
  return (
    <div className="grid grid-cols-2 gap-x-6 gap-y-4 text-[13px] min-[900px]:grid-cols-3">
      {KNOBS.map(([key, label, does, min, max, step]) => (
        <label key={key} title={does}>
          <span className="flex justify-between font-medium">{label}<span className="font-normal text-muted">{settings[key]}</span></span>
          <input type="range" min={min} max={max} step={step} value={settings[key]} onChange={(e) => void setSettings({ [key]: Number(e.target.value) })} className="mt-1.5 block w-full accent-accent" />
        </label>
      ))}
      <label title="In tokens. Empty ends when the model is done" className="flex items-center justify-between gap-3 font-medium">
        Longest reply
        <input
          type="number"
          min={1}
          value={settings.maxTokens < 0 ? '' : settings.maxTokens}
          placeholder="No limit"
          onChange={(e) => void setSettings({ maxTokens: e.target.value === '' ? -1 : Math.max(1, Math.round(Number(e.target.value))) })}
          className={`${INPUT} w-24 font-normal`}
        />
      </label>
    </div>
  )
}
