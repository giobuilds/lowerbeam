import { useEffect, useState } from 'react'
import type { DataUsage } from '@shared/types.js'
import { useChatStore } from '../state/chatStore.js'
import { Confirm } from './Confirm.js'
import { BUTTON, INPUT, Problem, ROWS, Row, Section } from './page.js'

type Kind = 'chats' | 'runs' | 'all'

const count = (n: number, one: string, many = `${one}s`): string => `${n} ${n === 1 ? one : many}`

const size = (bytes: number): string =>
  bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : bytes < 1024 ** 3 ? `${(bytes / 1024 ** 2).toFixed(1)} MB` : `${(bytes / 1024 ** 3).toFixed(2)} GB`

/**
 * What the app keeps, by kind, and getting rid of it: each kind by itself,
 * everything at once, and the files of old runs after a while.
 */
export function AppData(): React.JSX.Element {
  const [usage, setUsage] = useState<DataUsage | null>(null)
  const [asking, setAsking] = useState<Kind | null>(null)
  const [error, setError] = useState('')
  const [erasing, setErasing] = useState(false)
  const failed = (err: unknown): void => setError((err as Error).message)
  useEffect(() => void window.llama.data.usage().then(setUsage).catch(failed), [])

  const act = async (what: Kind): Promise<void> => {
    setAsking(null)
    setError('')
    try {
      if (what === 'runs') setUsage(await window.llama.data.deleteRuns())
      // Replies still streaming would write their chats back; they stop first.
      else if (what === 'chats') setUsage(await useChatStore.getState().forgetAll(() => window.llama.data.deleteConversations()))
      else {
        setErasing(true)
        await window.llama.data.deleteAll()
      }
    } catch (err) {
      setErasing(false)
      failed(err)
    }
  }
  const keep = (days: number | null): void => {
    setError('')
    void window.llama.data.setRetention(days).then(setUsage).catch(failed)
  }

  const chats = usage && { count: count(usage.conversations.count, 'chat'), size: size(usage.conversations.bytes + usage.slots.bytes) }
  const runs = usage && { count: `${count(usage.runs.count, 'run')} and ${count(usage.workspaces.count, 'copy', 'copies')} of projects`, size: size(usage.runs.bytes + usage.workspaces.bytes) }
  const noChats = !usage?.conversations.count
  const noRuns = !usage?.runs.count && !usage?.workspaces.count
  const hint = (of: { count: string; size: string } | null, nothing: boolean): string => (!of ? 'Measuring…' : nothing ? 'None' : `${of.count} · ${of.size}`)
  const remove = (what: Kind, label: string, nothing: boolean): React.JSX.Element => (
    <button type="button" disabled={!usage || erasing || nothing} onClick={() => setAsking(what)} className={`${BUTTON} text-rose-300`}>{label}</button>
  )

  return (
    <Section title="Data">
      <div className="flex flex-col gap-2">
        {error && <Problem onDismiss={() => setError('')}>{error}</Problem>}
        <div className={ROWS}>
          <Row label="Chats" hint={hint(chats, noChats)}>{remove('chats', 'Delete chats', noChats)}</Row>
          <Row label="Work runs" hint={hint(runs, noRuns)}>{remove('runs', 'Delete Work runs', noRuns)}</Row>
          <Row label="Keep the files of Work runs" hint={usage?.retentionDays ? 'After that, a run cannot be applied or undone.' : null} title="The copies of projects, and what commands said">
            <select aria-label="Keep the files of Work runs" value={usage?.retentionDays ?? ''} disabled={!usage || erasing} onChange={(e) => keep(e.target.value ? Number(e.target.value) : null)} className={INPUT}>
              <option value="">Always</option>
              {[7, 14, 30, 90].map((days) => <option key={days} value={days}>{days} days</option>)}
            </select>
          </Row>
          <Row label="All app data" hint={erasing ? <span role="status">Stopping everything to delete it…</span> : usage ? `${size(usage.total)} in ${usage.path}` : 'Measuring…'}>
            {remove('all', 'Delete all app data', false)}
          </Row>
        </div>
      </div>
      {asking === 'chats' && (
        <Confirm title="Delete all chats?" act="Delete chats" onAct={() => void act('chats')} onClose={() => setAsking(null)}>{chats?.count}, {chats?.size}.</Confirm>
      )}
      {asking === 'runs' && (
        <Confirm title="Delete all Work runs?" act="Delete Work runs" onAct={() => void act('runs')} onClose={() => setAsking(null)}>
          {runs?.count}, {runs?.size}. What you applied stays in your projects, but cannot be undone any more.
        </Confirm>
      )}
      {asking === 'all' && (
        <Confirm title="Delete all app data?" act="Delete all app data" onAct={() => void act('all')} onClose={() => setAsking(null)}>
          Chats, Work runs, settings, launch profiles, the speech model and the llama.cpp you downloaded. Your models and projects stay. Lowerbeam restarts as new, with Offline switched off.
        </Confirm>
      )}
    </Section>
  )
}
