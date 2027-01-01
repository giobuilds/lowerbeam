import type { ModelEntryView } from '@shared/types.js'
import { fileName } from '@shared/paths.js'
import { modelIdOf } from '@shared/served.js'

/** What a model is called among these. Two files can hold one model. Then its quant tells them apart. */
export function modelTitle(model: ModelEntryView, all: ModelEntryView[]): string {
  const name = model.name || modelIdOf(model.path)
  const alike = all.filter((other) => (other.name || modelIdOf(other.path)) === name)
  if (alike.length < 2) return name
  // Two of the same quant are only told apart by their files.
  return `${name} ${model.quant && alike.filter((other) => other.quant === model.quant).length === 1 ? model.quant : fileName(model.path)}`
}
