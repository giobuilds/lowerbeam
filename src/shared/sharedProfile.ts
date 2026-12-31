/**
 * Launch settings and speeds people share, kept in a public GitHub repository.
 *
 * What *Share* sends is `profileText`, line by line what its window shows. A
 * job in that repository reads those lines, once the maintainer has approved
 * them, and adds them to the list without a name. The app reads the list back
 * when someone asks for a matching profile, and takes nothing from it that is
 * not one of the values below: no flags, no paths, no addresses.
 */
import { z } from 'zod'
import { fileName } from './paths.js'
import { alreadyHere, STARTERS } from './starterModels.js'
import { DEFAULT_LAUNCH_CONFIG, KV_CACHE_TYPES, type BinaryInfo, type GpuDevice, type GraphicsView, type LaunchConfig, type LaunchProfileView, type SetupView } from './types.js'

const REPOSITORY = 'https://github.com/giobuilds/lowerbeam-profiles'
export const PROFILES_PAGE = `${REPOSITORY}/blob/main/PROFILES.md`

// The repository's own check, scripts/profile.mjs there, has the same limits.
const NAME = z.string().regex(/^[A-Za-z0-9][A-Za-z0-9 .,+/@_-]{0,79}$/)
const FILE = z.string().regex(/^[A-Za-z0-9][A-Za-z0-9 ._+()-]{0,150}\.gguf$/i)
const REPO = z.string().regex(/^[A-Za-z0-9][\w.-]{0,95}\/[A-Za-z0-9][\w.-]{0,95}$/)
const FLAG = z.string().regex(/^--?[a-z][a-z0-9-]{0,39}$/i)
const GB = z.number().int().min(1).max(4096)

export const sharedProfileSchema = z.object({
  processor: NAME.nullable(),
  graphics: NAME.nullable(),
  /** Null without a graphics card of its own: integrated graphics use the computer's memory. */
  graphicsGb: GB.nullable(),
  memoryGb: GB,
  system: z.enum(['Windows', 'Linux']),
  file: FILE,
  bytes: z.number().int().positive().max(1e13),
  /** Where it is on Hugging Face, when that is known. */
  repo: REPO.nullable(),
  /** The number of the llama.cpp build. */
  build: z.number().int().positive().max(1e9).nullable(),
  /** What it ran on: `CPU`, or how llama.cpp reached the graphics. */
  backend: z.string().regex(/^[A-Za-z]{2,12}$/),
  /** Null where llama.cpp chose them. */
  gpuLayers: z.number().int().min(0).max(9999).nullable(),
  context: z.number().int().positive().max(1 << 24).nullable(),
  cacheTypeK: z.enum(KV_CACHE_TYPES),
  cacheTypeV: z.enum(KV_CACHE_TYPES),
  flashAttn: z.boolean(),
  parallel: z.number().int().min(1).max(64),
  /** Layers with their experts in ordinary memory. -1 is all of them. */
  cpuMoeLayers: z.number().int().min(-1).max(9999),
  /** Where images are read, when the model can read them. */
  images: z.enum(['graphics', 'processor']).nullable(),
  speculative: z.enum(['auto', 'off', 'mtp', 'ngram', 'draft']),
  /** Only their names. */
  extraFlags: z.array(FLAG).max(10),
  /** Tokens a second. */
  speed: z.number().positive().max(1e5)
})

export type SharedProfile = z.infer<typeof sharedProfileSchema>

/** A computer, as far as a profile says. */
export type Computer = Pick<SharedProfile, 'processor' | 'graphics' | 'graphicsGb' | 'memoryGb' | 'system'>

const MIB_A_GB = 1024

/** A name without what drivers add: "AMD Radeon RX 6600 (RADV NAVI23)" is an RX 6600 on Windows too. */
function tidy(name: string): string {
  const plain = name.replace(/\([^)]*\)/g, ' ').replace(/[^A-Za-z0-9 .,+/@_-]/g, ' ').replace(/\s+/g, ' ').trim()
  return plain.replace(/^[^A-Za-z0-9]+/, '').slice(0, 80).trim()
}

/** This computer. A card of its own counts over graphics that are part of the processor. */
export function thisComputer(setup: SetupView, graphics: GraphicsView | null, devices: readonly GpuDevice[]): Computer {
  const found = graphics?.devices ?? []
  const partOfProcessor = (name: string): boolean => found.some((one) => one.name === name && one.integrated === true)
  const cards = graphics?.shared ? [] : devices.filter((device) => !partOfProcessor(device.name))
  const names = cards.length > 0 ? cards.map((card) => card.name) : found.map((one) => one.name)
  const cardMiB = cards.reduce((sum, card) => sum + card.totalMiB, 0)
  return {
    processor: (setup.processor && tidy(setup.processor)) || null,
    graphics: tidy(names.map(tidy).join(' + ')) || null,
    graphicsGb: Math.round(cardMiB / MIB_A_GB) || null,
    // A little less than what is installed is what a system reports.
    memoryGb: Math.ceil(setup.ramBytes / MIB_A_GB ** 3),
    system: setup.system
  }
}

/** What *Share* would send of a launch that worked, or why it cannot be sent. */
export function profileToShare(
  launch: LaunchProfileView,
  about: { computer: Computer; bytes: number; repo: string | null; binary: BinaryInfo; device: GpuDevice | null; speed: number }
): { profile: SharedProfile } | { problem: string } {
  const { config } = launch
  const { binary, device } = about
  const onProcessor = !device || (!config.autoFit && config.gpuLayers === 0)
  const file = fileName(launch.modelPath)
  const context = config.autoFit || config.contextSize <= 0 ? launch.actualContext : config.contextSize
  const parsed = sharedProfileSchema.safeParse({
    ...about.computer,
    file,
    bytes: about.bytes,
    repo: about.repo ?? alreadyHere({ file, bytes: about.bytes }, STARTERS.map((one) => ({ fileName: one.file, fileSize: one.bytes, repo: one.repo })))?.repo ?? null,
    build: Number(/\bbuild:? (\d+)/i.exec(binary.version)?.[1] ?? /\bb(\d{3,})\b/.exec(binary.version)?.[1]) || null,
    backend: onProcessor ? 'CPU' : (/^[a-z]+/i.exec(device.id)?.[0] ?? 'GPU'),
    gpuLayers: config.autoFit ? null : onProcessor ? 0 : config.gpuLayers,
    context: context || null,
    cacheTypeK: config.cacheTypeK,
    cacheTypeV: config.cacheTypeV,
    flashAttn: config.flashAttn,
    parallel: config.parallel,
    cpuMoeLayers: config.cpuMoeLayers,
    images: config.mmprojPath ? (config.mmprojOffload === false || onProcessor ? 'processor' : 'graphics') : null,
    speculative: config.speculative ?? 'auto',
    extraFlags: flagNames(config.extraArgs, binary),
    speed: Number(about.speed.toFixed(1))
  })
  if (parsed.success) return { profile: parsed.data }
  const where = parsed.error.issues[0]?.path[0]
  return { problem: where === 'file' ? 'The name of this model file has characters the list does not take.' : `The list does not take this one (${String(where)}).` }
}

/** A value can start with a dash as well, so only what llama.cpp itself lists counts as a flag. */
function flagNames(args: string, binary: BinaryInfo): string[] {
  const known = new Set([...binary.flags, ...binary.flagDocs.flatMap((doc) => doc.names.split(/[,\s]+/))])
  const names = args.split(/\s+/).map((arg) => arg.split('=')[0]!)
  return [...new Set(names)].filter((name) => FLAG.safeParse(name).success && known.has(name)).slice(0, 10)
}

/** What a profile says, as *Share* shows and sends it. */
export function profileLines(profile: SharedProfile): [string, string][] {
  const lines: [string, string | null][] = [
    ['Processor', profile.processor],
    ['Graphics', profile.graphics ?? 'none'],
    ['Graphics memory', profile.graphicsGb ? `${profile.graphicsGb} GB` : null],
    ['Memory', `${profile.memoryGb} GB`],
    ['System', profile.system],
    ['Model', profile.file],
    ['Model size', `${profile.bytes} bytes`],
    ['From', profile.repo],
    ['llama.cpp build', profile.build ? String(profile.build) : null],
    ['Runs on', profile.backend],
    ['GPU layers', profile.gpuLayers === null ? 'chosen by llama.cpp' : String(profile.gpuLayers)],
    ['Context', profile.context ? `${profile.context} tokens` : null],
    ['KV cache', `${profile.cacheTypeK} / ${profile.cacheTypeV}`],
    ['Flash attention', profile.flashAttn ? 'on' : 'off'],
    ['Parallel chats', String(profile.parallel)],
    ['MoE layers on the CPU', profile.cpuMoeLayers ? (profile.cpuMoeLayers === -1 ? 'all' : String(profile.cpuMoeLayers)) : null],
    ['Images read by', profile.images],
    ['Speculative decoding', profile.speculative],
    ['Extra flags', profile.extraFlags.join(' ') || null],
    ['Speed', `${profile.speed} tokens a second`]
  ]
  return lines.filter((line): line is [string, string] => line[1] !== null)
}

/** The form in the public repository, filled in. Its field ids are those of `profile.yml` there. */
export function shareUrl(profile: SharedProfile): string {
  const text = profileLines(profile).map(([name, value]) => `${name}: ${value}`).join('\n')
  return `${REPOSITORY}/issues/new?${new URLSearchParams({ template: 'profile.yml', title: modelTitle(profile.file), profile: text })}`
}

/** What the list holds that this version can read. The rest may be from a newer one. */
export function readList(body: unknown): SharedProfile[] {
  const rows = (body as { profiles?: unknown } | null)?.profiles
  if (!Array.isArray(rows)) return []
  return rows.flatMap((row) => {
    const parsed = sharedProfileSchema.safeParse(row)
    return parsed.success ? [parsed.data] : []
  })
}

/**
 * The profiles that can be expected to work here, from the computer most like
 * this one: for one model file, or the best of each. Newer ones are at the end
 * of the list, and go first among equals.
 */
export function matching(list: readonly SharedProfile[], here: Computer, model?: { fileName: string; fileSize: number }, most = 3): SharedProfile[] {
  const near = list
    .filter((one) => (model ? alreadyHere(one, [model]) : one.repo) && worksOn(one, here))
    .reverse()
    .sort((a, b) => distance(a, here) - distance(b, here))
  const best = model ? near : near.filter((one, i) => near.findIndex((other) => other.file === one.file && other.bytes === one.bytes) === i)
  return best.slice(0, most)
}

/** Settings that fit a computer with less memory than this one fit here. A far larger card would be wasted on them. */
function worksOn(one: SharedProfile, here: Computer): boolean {
  if (here.graphicsGb === null) {
    const without = one.backend === 'CPU' || (one.graphicsGb === null && here.graphics !== null)
    return without && one.memoryGb <= here.memoryGb
  }
  if (one.backend === 'CPU' || one.graphicsGb === null) return false
  if (one.graphicsGb > here.graphicsGb || one.graphicsGb * 2 < here.graphicsGb) return false
  const allOnCard = one.cpuMoeLayers === 0 && one.bytes / 1024 ** 3 + 1 < one.graphicsGb
  return allOnCard || one.memoryGb <= here.memoryGb
}

const same = (a: string | null, b: string | null): boolean => a !== null && a.toLowerCase() === b?.toLowerCase()

/** The graphics decide most, then the processor, then the memory. */
function distance(one: SharedProfile, here: Computer): number {
  // Some cards are sold with more than one size of memory.
  const graphics = (same(one.graphics, here.graphics) ? 0 : 1000) + 10 * Math.abs((one.graphicsGb ?? 0) - (here.graphicsGb ?? 0))
  const processor = same(one.processor, here.processor) ? 0 : 100
  return graphics + processor + Math.min(99, Math.abs(one.memoryGb - here.memoryGb))
}

/** Whether the speed someone else got says much about this computer. */
export const sameGraphics = (one: SharedProfile, here: Computer): boolean => same(one.graphics, here.graphics)

/** "Ryzen 7 5700X · RX 6600 8 GB · 32 GB" */
export function computerTitle(one: Computer): string {
  const short = (name: string): string => name.replace(/^\d+th Gen /, '').replace(/\b(AMD|Intel|NVIDIA|GeForce|Radeon(?= RX)) /g, '')
  const graphics = one.graphics && [short(one.graphics), one.graphicsGb && `${one.graphicsGb} GB`].filter(Boolean).join(' ')
  return [one.processor && short(one.processor), graphics, `${one.memoryGb} GB`].filter(Boolean).join(' · ')
}

/** The name the setup gives a model, or that of its file. */
export function modelTitle(file: string): string {
  return STARTERS.find((one) => one.file === file)?.name ?? file.replace(/\.gguf$/i, '')
}

/** "41 tokens a second" */
export const tokensASecond = (speed: number): string => `${speed < 10 ? Number(speed.toFixed(1)) : Math.round(speed)} tokens a second`

/** The launch a profile describes, for a file here. What it does not say stays as the app has it. */
export function launchFromShared(one: SharedProfile, modelPath: string, projectorPath: string | null): LaunchConfig {
  return {
    ...DEFAULT_LAUNCH_CONFIG,
    modelPath,
    autoFit: one.gpuLayers === null,
    ...(one.gpuLayers !== null && { gpuLayers: one.gpuLayers, contextSize: one.context ?? DEFAULT_LAUNCH_CONFIG.contextSize }),
    cacheTypeK: one.cacheTypeK,
    cacheTypeV: one.cacheTypeV,
    flashAttn: one.flashAttn,
    parallel: one.parallel,
    cpuMoeLayers: one.cpuMoeLayers,
    mmprojPath: projectorPath,
    mmprojOffload: one.images !== 'processor',
    // A draft model is a second file, and which one is not in a profile.
    speculative: one.speculative === 'draft' ? 'auto' : one.speculative
  }
}

export function comparisonLine(said: number, got: number): string {
  return `The shared profile says ${tokensASecond(said)}. This computer got ${tokensASecond(got).replace(/ tokens.*/, '')}.`
}
