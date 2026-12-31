import { useEffect, useMemo, useRef, useState } from 'react'
import { useServerStore } from '../state/serverStore.js'
import { INPUT, LINK, Section } from '../components/page.js'
import type { LogLine } from '@shared/types.js'

const STREAM_COLOR: Record<LogLine['stream'], string> = {
  app: 'text-accent',
  stderr: 'text-slate-300',
  stdout: 'text-slate-400'
}

/** What llama-server says. */
export function LogPane(): React.JSX.Element {
  const logs = useServerStore((s) => s.logs)
  const [filter, setFilter] = useState('')
  const [follow, setFollow] = useState(true)
  const scrollRef = useRef<HTMLDivElement>(null)

  const visible = useMemo(() => {
    if (!filter.trim()) return logs
    const needle = filter.toLowerCase()
    return logs.filter((l) => l.text.toLowerCase().includes(needle))
  }, [logs, filter])

  useEffect(() => {
    if (!follow) return
    const el = scrollRef.current
    if (el) el.scrollTop = el.scrollHeight
  }, [visible, follow])

  // Turning off follow when the user scrolls up is what makes the pane usable
  // while the server is spewing — otherwise every new line yanks them back down.
  const onScroll = (): void => {
    const el = scrollRef.current
    if (!el) return
    const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 40
    setFollow(atBottom)
  }

  return (
    <Section
      title="Log"
      aside={
        <>
          {!follow && <button type="button" onClick={() => setFollow(true)} className={LINK}>Go to the end</button>}
          <input aria-label="Filter the log" type="search" value={filter} onChange={(e) => setFilter(e.target.value)} placeholder="Filter" className={`${INPUT} h-7 w-44`} />
        </>
      }
    >
      <div
        ref={scrollRef}
        onScroll={onScroll}
        tabIndex={0}
        role="log"
        aria-label="Log"
        className="h-64 overflow-y-auto rounded-lg border border-edge bg-ink px-3 py-2 font-mono text-xs leading-[1.5]"
      >
        {visible.length === 0 ? <p className="text-muted">Nothing yet.</p> : visible.map((line) => (
          <div key={line.seq} className={`whitespace-pre-wrap break-all ${STREAM_COLOR[line.stream]}`}>
            {line.text}
          </div>
        ))}
      </div>
    </Section>
  )
}
