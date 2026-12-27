/**
 * A measurement to share, as a GitHub issue form with its fields filled in.
 *
 * Nothing is sent from here: the form opens in the browser and the person
 * reads it before submitting. It still leaves out what they may not think to
 * look for, so no path, no file outside the model's own name, and only the
 * names of any extra flags, since a value can be a key or a folder.
 */
import type { BinaryInfo, GpuDevice, LaunchProfileView } from './types.js'

const FORM = 'https://github.com/giobuilds/lowerbeam/issues/new'

/** Field ids are those of `.github/ISSUE_TEMPLATE/measurement.yml`. */
export function measurementUrl(
  profile: LaunchProfileView,
  tokPerSec: number | null,
  about: { version: string; binary: BinaryInfo | null; device: GpuDevice | null }
): string {
  const { config } = profile
  const { binary, device } = about
  const model = baseName(profile.modelName || profile.modelPath)
  const fields: Record<string, string> = {
    template: 'measurement.yml',
    title: `Measurement: ${model}`,
    version: about.version,
    gpu: device ? `${device.name}, ${(device.totalMiB / 1024).toFixed(0)} GB` : 'CPU only',
    llamacpp: binary ? [binary.version, device?.id.replace(/\d+$/, '')].filter(Boolean).join(', ') : '',
    model,
    context: String(profile.actualContext ?? (config.contextSize > 0 ? config.contextSize : '')),
    settings: settings(config).join('\n'),
    speed: tokPerSec === null ? '' : `tg ${tokPerSec.toFixed(1)} t/s`,
    notes: tokPerSec === null ? '' : 'Measured by Lowerbeam on a short reply after launch.'
  }
  return `${FORM}?${new URLSearchParams(Object.entries(fields).filter(([, value]) => value))}`
}

function settings(config: LaunchProfileView['config']): string[] {
  const flags = config.extraArgs.split(/\s+/).filter((arg) => /^--?[a-z]/i.test(arg)).map((arg) => arg.split('=')[0])
  return [
    config.autoFit ? 'GPU layers: chosen by llama.cpp (--fit)' : `GPU layers: ${config.gpuLayers}`,
    `KV cache: ${config.cacheTypeK} / ${config.cacheTypeV}`,
    `Flash attention: ${config.flashAttn ? 'on' : 'off'}`,
    `Parallel slots: ${config.parallel}`,
    ...(config.cpuMoeLayers ? [`MoE layers on the CPU: ${config.cpuMoeLayers === -1 ? 'all' : config.cpuMoeLayers}`] : []),
    ...(config.mmprojPath ? [`Image projector: ${config.mmprojOffload === false ? 'CPU' : 'GPU'}`] : []),
    ...(config.speculative && config.speculative !== 'off' ? [`Speculative decoding: ${config.speculative}`] : []),
    ...(flags.length ? [`Extra flags: ${flags.join(' ')}`] : [])
  ]
}

const baseName = (path: string): string => path.split(/[\\/]/).pop()!.replace(/\.gguf$/i, '')
