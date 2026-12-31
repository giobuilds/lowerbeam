import { HYBRID_Q4_CARD_MIB } from './moeFit.js'

/**
 * The models the first-run setup offers, and which of them for which computer.
 *
 * A short list, so nobody has to know what a quant is before the first chat.
 * Everything else is under Models. The sizes are those on Hugging Face; the
 * download itself goes by what the site says at the time.
 */

export interface Starter {
  name: string
  repo: string
  file: string
  bytes: number
  /** Reads images too, with a second file that is downloaded beside it. */
  imageBytes: number
}

const starter = (name: string, repo: string, file: string, bytes: number, imageBytes = 0): Starter => ({ name, repo, file, bytes, imageBytes })

const QWEN_9B = starter('Qwen3.5 9B', 'unsloth/Qwen3.5-9B-GGUF', 'Qwen3.5-9B-Q4_K_M.gguf', 5_680_522_464, 918_166_080)
const QWEN_4B = starter('Qwen3.5 4B', 'unsloth/Qwen3.5-4B-GGUF', 'Qwen3.5-4B-Q4_K_M.gguf', 2_740_937_888, 672_423_616)
const QWEN_2B = starter('Qwen3.5 2B', 'unsloth/Qwen3.5-2B-GGUF', 'Qwen3.5-2B-Q4_K_M.gguf', 1_280_835_840, 668_227_264)
const GEMMA_E4B = starter('Gemma 4 E4B', 'unsloth/gemma-4-E4B-it-GGUF', 'gemma-4-E4B-it-Q4_K_M.gguf', 4_977_171_584, 990_372_672)
const GEMMA_E2B = starter('Gemma 4 E2B', 'unsloth/gemma-4-E2B-it-GGUF', 'gemma-4-E2B-it-Q4_K_M.gguf', 3_106_738_272, 985_654_080)
const CODER_REPO = 'unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF'
const CODER = starter('Qwen3-Coder 30B-A3B', CODER_REPO, 'Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf', 18_556_689_568)
/** For the cards moeFit.ts gives this quant. */
const CODER_SMALL = starter('Qwen3-Coder 30B-A3B', CODER_REPO, 'Qwen3-Coder-30B-A3B-Instruct-UD-IQ2_M.gguf', 10_837_007_520)

/** All of them, whichever computer they are for. */
export const STARTERS: readonly Starter[] = [QWEN_9B, QWEN_4B, QWEN_2B, GEMMA_E4B, GEMMA_E2B, CODER, CODER_SMALL]

export interface Computer {
  /** Memory of a graphics card of its own. Null without one: integrated graphics use the computer's. */
  cardMiB: number | null
  ramMiB: number
}

export interface Offer extends Starter {
  why: string
}

const MIB = 1024 * 1024
/** What a model needs beside its file: the context, and what llama.cpp works with. */
const BESIDE_MIB = 1024
/** What the system and other programs keep. */
const SYSTEM_MIB = 6 * 1024

const needs = (model: Starter): number => model.bytes / MIB + BESIDE_MIB
/** A little of a card's memory is always in use. */
const onCard = (computer: Computer): number => (computer.cardMiB ?? 0) * 0.9
const inMemory = (computer: Computer): number => Math.max(0, computer.ramMiB - SYSTEM_MIB)

/**
 * Up to three, the recommended one first: the largest that answers at a good
 * speed, a quicker one or a better one, and one made for coding where the
 * computer can hold it. That one is a mixture of experts, which runs well with
 * most of it in ordinary memory.
 */
export function starters(computer: Computer): Offer[] {
  const [first, second] = pair(computer)
  const offers: Offer[] = [{ ...first, why: 'Recommended' }]
  if (second) offers.push(second)
  const coder = (computer.cardMiB ?? Infinity) >= HYBRID_Q4_CARD_MIB && fitsBoth(CODER, computer) ? CODER : CODER_SMALL
  if (fitsBoth(coder, computer) && computer.ramMiB > 14 * 1024) offers.push({ ...coder, why: 'Made for coding' })
  return offers
}

const fitsBoth = (model: Starter, computer: Computer): boolean => needs(model) <= onCard(computer) + inMemory(computer)

function pair(computer: Computer): [Starter, Offer | null] {
  if (needs(QWEN_9B) <= onCard(computer)) return [QWEN_9B, { ...GEMMA_E4B, why: 'Faster replies' }]
  if (needs(QWEN_4B) <= onCard(computer)) return [QWEN_4B, { ...GEMMA_E2B, why: 'Faster replies' }]
  // The processor or integrated graphics do the work, so speed is what decides.
  if (computer.ramMiB > 11 * 1024) return [QWEN_4B, { ...QWEN_2B, why: 'Faster replies' }]
  return [QWEN_2B, computer.ramMiB > 7 * 1024 ? { ...QWEN_4B, why: 'Better answers, slower' } : null]
}

/** The file on this computer that is this one, wherever it is kept. */
export function alreadyHere<T extends { fileName: string; fileSize: number }>(offer: Pick<Starter, 'file' | 'bytes'>, models: readonly T[]): T | undefined {
  return models.find((model) => model.fileName === offer.file && model.fileSize === offer.bytes)
}

/** Whether a model someone already has can be expected to run here. */
export function canHold(bytes: number, computer: Computer): boolean {
  return bytes / MIB + BESIDE_MIB <= onCard(computer) + Math.max(0, computer.ramMiB - SYSTEM_MIB / 2)
}

/** "5.7 GB", as a download is counted everywhere else. */
export function gigabytes(bytes: number): string {
  const gb = bytes / 1e9
  return gb < 0.95 ? `${Math.round(bytes / 1e6)} MB` : `${gb < 10 ? gb.toFixed(1) : Math.round(gb)} GB`
}

/** Installed memory. The system reports a little less than what is in the computer. */
export function installedGb(mib: number): string {
  return `${Math.ceil(mib / 1024)} GB`
}
