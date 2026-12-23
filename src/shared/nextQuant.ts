/**
 * "Try the next quant up": after a launch, the same model one quant higher,
 * when the VRAM still free would hold it.
 *
 * Quants of one model differ in their weights only; the KV cache and compute
 * buffers are the same shape. So what a bigger quant costs is the difference
 * in file size, and what it has to fit into is the VRAM free while the
 * smaller one runs. Generation reads every weight for each token, so it is
 * slower by about the same ratio.
 */
import { quantToken } from './moeFit.js'

/** The free memory llama.cpp's own --fit keeps in hand, which a launch here should leave too. */
export const NEXT_QUANT_MARGIN_MIB = 1024
/** A file this much bigger or less is the same quality with a different layout, not a step up. */
const MIN_STEP = 1.05

export interface QuantFile {
  path: string
  size: number
  isProjector?: boolean
  isDraft?: boolean
  shard?: boolean
}

export interface QuantStep {
  path: string
  size: number
  quant: string
  extraMiB: number
  /** The share of generation speed it would cost, 0 to 1. */
  slower: number
}

/** The file name with its quant taken out, so two quants of one model compare equal. */
export function modelStem(path: string): string | null {
  const name = (path.split(/[/\\]/).pop() ?? path).toLowerCase().replace(/\.gguf$/, '')
  const quant = quantToken(name)
  if (!quant) return null
  return name
    .replace(quant.toLowerCase(), '')
    .split(/[.\-_]+/)
    .filter((part) => part && part !== 'ud')
    .join('-')
}

const FULL_PRECISION = new Set(['F16', 'BF16', 'F32'])

/**
 * The smallest quant of the same model that is a real step up and still fits
 * in `freeMiB` with the margin left. Full precision is never offered: it
 * halves the speed for a difference Q8_0 already makes small.
 */
export function nextQuantUp(current: QuantFile, files: readonly QuantFile[], freeMiB: number, marginMiB = NEXT_QUANT_MARGIN_MIB): QuantStep | null {
  const stem = modelStem(current.path)
  if (!stem || current.size <= 0) return null
  let best: QuantStep | null = null
  for (const file of files) {
    if (file.isProjector || file.isDraft || file.shard) continue
    const quant = quantToken(file.path.split(/[/\\]/).pop() ?? file.path)
    if (!quant || FULL_PRECISION.has(quant) || modelStem(file.path) !== stem) continue
    if (file.size < current.size * MIN_STEP) continue
    const extraMiB = (file.size - current.size) / (1024 * 1024)
    if (extraMiB + marginMiB > freeMiB) continue
    if (!best || file.size < best.size) {
      best = { path: file.path, size: file.size, quant, extraMiB, slower: 1 - current.size / file.size }
    }
  }
  return best
}

/**
 * What to offer: the fitting quant on disk, else one from the repo. A quant on
 * disk that was turned down ends it, rather than reaching past it for a
 * bigger download.
 */
export async function chooseNextQuant(
  local: QuantStep | null,
  declined: (step: QuantStep) => boolean,
  fromRepo: () => Promise<QuantStep | null>
): Promise<{ step: QuantStep; fromRepo: boolean } | null> {
  if (local) return declined(local) ? null : { step: local, fromRepo: false }
  const remote = await fromRepo()
  return remote && !declined(remote) ? { step: remote, fromRepo: true } : null
}

/**
 * The Hugging Face repo a local file came from: the download that wrote it,
 * or the hub cache's `models--org--name` folder.
 */
export function repoOf(modelPath: string, downloads: readonly { repo: string; modelPath: string | null }[]): string | null {
  const job = downloads.find((d) => d.modelPath === modelPath)
  if (job) return job.repo
  const hub = modelPath.match(/[/\\]models--([^/\\]+?)--([^/\\]+)[/\\]snapshots[/\\]/)
  return hub ? `${hub[1]}/${hub[2]}` : null
}
