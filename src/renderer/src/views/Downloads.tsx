import { useEffect, useState } from 'react'
import { FIT_RANK, recommendedFile, useDownloadStore } from '../state/downloadStore.js'
import { useServerStore } from '../state/serverStore.js'
import type { Comfort, DownloadJob, FitVerdict, HfFile, RemoteFit } from '@shared/types.js'
import { fileName } from '@shared/paths.js'
import { Icon } from '../components/Icon.js'
import { sizeOf } from '../components/InstalledModels.js'
import { IconButton, LINK, Problem, ROWS, Section, TAG } from '../components/page.js'

/** How many are listed until someone asks for more. */
const FIRST = 6

const compact = (n: number): string =>
  n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e3 ? `${Math.round(n / 1e3)}k` : String(n)

/**
 * Finding a model to download.
 *
 * Search and quant choice come from the Hugging Face API. The transfer, and the
 * matching mmproj, are fetched and checked natively (src-tauri/src/hf.rs).
 */
export function FindModels(): React.JSX.Element {
  const { query, results, searching, expanded, chatOnly, error } = useDownloadStore()
  const { setQuery, search, expand, setChatOnly, clearError } = useDownloadStore.getState()
  const [all, setAll] = useState(false)

  useEffect(() => {
    if (results.length === 0) void search()
    // Intentionally once on mount: the popular list is a starting point, not
    // something to refetch on every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  return (
    <Section
      title="Find models"
      aside={
        <label className="flex items-center gap-1.5 text-xs text-muted" title="Off, the parts that only help another model write faster are listed too.">
          <input type="checkbox" checked={chatOnly} onChange={(e) => setChatOnly(e.target.checked)} className="accent-accent" />
          Only for chat
        </label>
      }
    >
      <div className="flex flex-col gap-2">
        <form role="search" onSubmit={(e) => { e.preventDefault(); void search() }} className="flex h-9 items-center gap-2 rounded-md border border-field bg-panel px-2.5 text-muted focus-within:border-accent">
          <Icon name={searching ? 'retry' : 'search'} className={searching ? 'size-4 animate-spin' : 'size-4'} />
          <input
            aria-label="Search Hugging Face"
            type="search"
            enterKeyHint="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search Hugging Face"
            className="min-w-0 flex-1 bg-transparent text-[13px] text-text outline-none"
          />
        </form>
        {error && <Problem onDismiss={clearError}>{error}</Problem>}
        {results.length === 0 && !searching && !error && <p role="status" className="px-3.5 py-2 text-[13px] text-muted">Nothing found.</p>}
        {results.length > 0 && (
          <ul className={ROWS}>
            {(all ? results : results.slice(0, FIRST)).map((m) => (
              <li key={m.id}>
                <button type="button" onClick={() => void expand(m.id)} aria-expanded={expanded === m.id} className="flex min-h-10 w-full items-center gap-2 px-3.5 py-1.5 text-left text-[13px]">
                  <Icon name={expanded === m.id ? 'open' : 'closed'} className="size-3.5 text-muted" />
                  <span className="min-w-0 flex-1 truncate font-medium">{m.id}</span>
                  {m.gated && <span title="Its makers ask you to accept their terms on Hugging Face first" className={TAG}>Needs an account</span>}
                  <span className="shrink-0 text-xs tabular-nums text-muted" title={`${m.downloads.toLocaleString()} downloads, ${m.likes.toLocaleString()} likes`}>
                    <span aria-hidden="true">↓ </span>
                    {compact(m.downloads)}
                    <span className="sr-only"> downloads</span>
                  </span>
                </button>
                {expanded === m.id && <Files repo={m.id} />}
              </li>
            ))}
            {!all && results.length > FIRST && (
              <li className="px-3.5 py-2"><button type="button" onClick={() => setAll(true)} className={LINK}>Show more</button></li>
            )}
          </ul>
        )}
      </div>
    </Section>
  )
}

/** The sizes one model comes in, the ones that suit this computer first. */
function Files({ repo }: { repo: string }): React.JSX.Element {
  const { files, filesLoading, fits, fitsLoading, sortBy, onlyFitting, chatOnly, jobs } = useDownloadStore()
  const { setSortBy, setOnlyFitting, start } = useDownloadStore.getState()
  const device = useServerStore((s) => s.devices[0] ?? null)
  const cardMiB = device ? device.totalMiB || device.freeMiB : null
  const line = 'px-9 pb-2.5 text-xs text-muted'

  if (filesLoading) return <p role="status" className={line}>Loading…</p>
  if (files.length === 0) return <p className={line}>Nothing here that llama.cpp can run.</p>
  const shown = orderFiles(files, fits, sortBy, onlyFitting, chatOnly)
  const best = recommendedFile(files, fits, cardMiB)
  return (
    <div className="pb-2.5 pl-9 pr-2.5">
      <div className="flex min-h-7 items-center gap-3 pb-1.5 text-xs text-muted">
        <span role="status" className="min-w-0 flex-1 truncate" title={device ? `${device.name}, ${device.freeMiB.toLocaleString()} MiB free` : undefined}>
          {fitsLoading ? 'Checking what fits…' : files.some((f) => f.isProjector) ? 'Reads images' : ''}
        </span>
        <label className="flex items-center gap-1.5">
          <input type="checkbox" checked={onlyFitting} onChange={(e) => setOnlyFitting(e.target.checked)} className="accent-accent" />
          Only what fits
        </label>
        <select aria-label="Sort by" value={sortBy} onChange={(e) => setSortBy(e.target.value as 'size' | 'fit' | 'speed')} className="h-7 rounded-md border border-field bg-ink px-1.5 text-xs text-text outline-none focus:border-accent">
          <option value="fit">Best fit</option>
          <option value="speed">Fastest</option>
          <option value="size">Smallest</option>
        </select>
      </div>
      <ul>
        {shown.map((f) => (
          <FileRow
            key={f.path}
            file={f}
            fit={fits[f.path] ?? null}
            best={f.path === best}
            coming={jobs.some((job) => job.repo === repo && job.file === f.path && (job.state === 'running' || job.state === 'queued'))}
            onStart={() => void start(repo, f)}
          />
        ))}
        {shown.length === 0 && <li className="py-1 text-xs text-muted">{onlyFitting ? 'None of these fit.' : 'None of these chat on their own.'}</li>}
      </ul>
    </div>
  )
}

/** Ordering and filtering by how well each quantisation suits this machine. */
function orderFiles(
  files: HfFile[],
  fits: Record<string, RemoteFit>,
  sortBy: 'size' | 'fit' | 'speed',
  onlyFitting: boolean,
  chatOnly: boolean
): HfFile[] {
  // Projectors are downloaded with their model, never chosen on their own.
  // Draft and MTP files are not chat models; they stay hidden until asked for.
  const choosable = files.filter((f) => !f.isProjector && !(chatOnly && f.isDraft))
  const visible = onlyFitting
    ? choosable.filter((f) => {
        const v = fits[f.path]?.verdict
        // While estimates are still loading, hiding everything would look
        // broken, so unknowns stay visible.
        return v === 'full' || v === 'hybrid' || v === undefined || v === 'unknown'
      })
    : choosable
  if (sortBy === 'size') return [...visible].sort((a, b) => a.size - b.size)
  if (sortBy === 'speed') {
    return [...visible].sort(
      (a, b) => (fits[b.path]?.tokensPerSecond ?? -1) - (fits[a.path]?.tokensPerSecond ?? -1)
    )
  }
  return [...visible].sort((a, b) => {
    const va = fits[a.path]?.verdict ?? 'unknown'
    const vb = fits[b.path]?.verdict ?? 'unknown'
    const ra = FIT_RANK[va]
    const rb = FIT_RANK[vb]
    if (ra !== rb) return ra - rb
    // Among models that fit, bigger is better: more bits at the same speed.
    // Among those that do not, bigger is strictly worse — every extra gigabyte
    // is more of the model spilling onto the CPU.
    return va === 'full' ? b.size - a.size : a.size - b.size
  })
}

/**
 * How a speed feels in conversation. Reading pace is roughly 5-10 tokens a
 * second, so above that the model keeps up with a person and below it waiting
 * becomes the experience.
 */
const COMFORT_STYLE: Record<Comfort, { className: string; title: string }> = {
  fast: { className: 'text-emerald-300', title: 'Faster than you can read' },
  comfortable: { className: 'text-emerald-200', title: 'Keeps up with reading' },
  slow: { className: 'text-amber-300', title: 'Noticeably slower than reading' },
  painful: { className: 'text-rose-300', title: 'Slow enough to be frustrating' },
  unknown: { className: 'text-muted', title: 'Not enough measurements yet to predict' }
}

const FIT_STYLE: Record<FitVerdict, { label: string; className: string; title: string }> = {
  full: { label: 'Fits', className: 'text-emerald-300', title: 'All of it goes in the graphics memory' },
  hybrid: { label: 'Fits with memory', className: 'text-sky-200', title: 'Its experts stay in the computer’s memory (--cpu-moe)' },
  partial: { label: 'Fits in part', className: 'text-amber-200', title: 'The rest runs on the processor, which is much slower' },
  cpu: { label: 'Processor only', className: 'text-rose-300', title: 'Too large for the graphics memory' },
  unknown: { label: 'Unknown', className: 'text-muted', title: 'What it needs could not be read' }
}

function FileRow({ file, fit, best, coming, onStart }: {
  file: HfFile
  fit: RemoteFit | null
  best: boolean
  /** It is being downloaded. */
  coming: boolean
  onStart: () => void
}): React.JSX.Element {
  // The quant is the part of the name people actually choose by.
  const quant = file.path.match(/(?:^|[.\-_])((?:IQ|Q)\d[A-Z0-9_]*|F16|BF16|F32)/i)?.[1] ?? null
  const style = FIT_STYLE[fit?.verdict ?? 'unknown']
  const wontLoad = fit?.placement === 'wont-load'
  const about = [`${style.title}${fit?.totalMiB ? `: about ${fit.totalMiB.toLocaleString()} MiB` : ''}`, fit?.note].filter(Boolean).join('.\n')
  return (
    <li className="flex min-h-9 items-center gap-3 border-t border-edge text-[13px]">
      <span className="flex min-w-0 flex-1 items-center gap-2" title={file.path}>
        <span className="truncate font-medium">{quant && !file.isDraft ? quant : fileName(file.path)}</span>
        {best && (
          <span className={TAG} title={fit?.verdict === 'hybrid' ? 'A larger one is slower: more of it is read from the computer’s memory.' : 'The largest that fits in the graphics memory'}>
            Best for this computer
          </span>
        )}
      </span>
      {fit?.tokensPerSecond != null && (
        <span className={`shrink-0 text-xs tabular-nums ${COMFORT_STYLE[fit.comfort].className}`} title={`${COMFORT_STYLE[fit.comfort].title}. ${fit.speedNotes.join(' ')}`}>
          ~{Math.round(fit.tokensPerSecond)} tok/s
        </span>
      )}
      {fit && (
        <span className={`shrink-0 text-xs ${wontLoad ? 'text-rose-300' : style.className}`} title={wontLoad ? 'Larger than all the memory of this computer' : about}>
          {wontLoad ? 'Too big' : style.label}
        </span>
      )}
      <span className="w-16 shrink-0 text-right text-xs tabular-nums text-muted" title={file.shard ? 'All its parts together' : undefined}>{sizeOf(file.size)}</span>
      <IconButton
        icon={coming ? 'retry' : 'download'}
        spin={coming}
        disabled={coming}
        label={`${coming ? 'Downloading' : 'Download'} ${file.path}`}
        title={coming ? 'Downloading' : 'Download'}
        onClick={onStart}
      />
    </li>
  )
}

/** Downloads in progress, and the ones that just finished. */
export function DownloadJobs(): React.JSX.Element {
  const jobs = useDownloadStore((s) => s.jobs)
  const { cancel, forget, clearFinished } = useDownloadStore.getState()
  const active = jobs.filter((j) => j.state === 'running' || j.state === 'queued')
  const recent = jobs.filter((j) => j.state !== 'running' && j.state !== 'queued').slice(0, 6)
  return (
    <Section
      title="Downloads"
      aside={recent.length > 0 && <button type="button" onClick={() => void clearFinished()} title="Clears this list. The files stay." className={LINK}>Clear</button>}
    >
      <ul className={ROWS}>
        {[...active, ...recent].map((j) => <JobRow key={j.id} job={j} onCancel={() => void cancel(j.id)} onForget={() => void forget(j.id)} />)}
      </ul>
    </Section>
  )
}

/**
 * What became of a download, judged from the disk rather than from the record.
 *
 * A stored entry says what happened at the time. The file may since have been
 * completed by another attempt, or deleted by hand.
 */
function outcomeOf(job: DownloadJob): { word: string; tone: string; why?: string } {
  const done = { word: 'Done', tone: 'text-emerald-300', why: 'It is in your list of models' }
  if (job.state === 'done') return job.onDisk === false ? { word: 'Deleted since', tone: 'text-muted' } : done
  if (job.state === 'failed') return { word: 'Failed', tone: 'text-rose-300' }
  if (job.onDisk) return done
  return { word: 'Cancelled', tone: 'text-muted', why: job.partialBytes ? `${sizeOf(job.partialBytes)} is kept. Downloading it again goes on from there.` : 'Nothing was kept' }
}

export function JobRow({ job, onCancel, onForget }: { job: DownloadJob; onCancel: () => void; onForget: () => void }): React.JSX.Element {
  const percent = job.expectedBytes > 0 ? Math.min(100, Math.floor((job.receivedBytes / job.expectedBytes) * 100)) : 0
  const going = job.state === 'running' || job.state === 'queued'
  const end = going ? null : outcomeOf(job)
  return (
    <li className="flex min-h-13 items-center gap-3 px-3.5 py-1.5 text-[13px]">
      <div className="min-w-0 flex-1">
        <span className="block truncate font-semibold" title={`${job.repo}/${job.file}`}>{fileName(job.file)}</span>
        {job.state === 'running' && (
          <span role="progressbar" aria-label={`Downloading ${job.file}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent} className="mt-1.5 block h-1.5 overflow-hidden rounded-full bg-raised">
            <span className="block h-full rounded-full bg-accent transition-all" style={{ width: `${percent}%` }} />
          </span>
        )}
        {job.state === 'failed' && job.error && <span className="line-clamp-2 text-xs text-rose-300" title={job.error}>{job.error}</span>}
      </div>
      <span title={end ? end.why : `${sizeOf(job.receivedBytes)} of ${sizeOf(job.expectedBytes)}`} className={`shrink-0 text-xs tabular-nums ${end?.tone ?? 'text-muted'}`}>
        {end?.word ?? (job.state === 'queued' ? 'Waiting' : `${percent}%`)}
      </span>
      <IconButton icon="close" label={`${going ? 'Cancel' : 'Clear'} ${job.file}`} title={going ? 'Cancel' : 'Clear. The file stays.'} onClick={going ? onCancel : onForget} />
    </li>
  )
}
