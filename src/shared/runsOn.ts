import type { GraphicsView, RunSpeed, RunsOn } from './types.js'

export const RUNS_ON: Record<RunsOn, string> = { graphics: 'Integrated graphics', processor: 'Processor' }

const speed = (of: RunSpeed | null): string => (of ? `${rounded(of.generation)} tokens a second` : 'could not run it')

function rounded(rate: number): string {
  return rate < 10 ? rate.toFixed(1) : String(Math.round(rate))
}

/** What the test found, in a sentence: "With qwen.gguf: graphics 5.2 tokens a second, processor 11 tokens a second." */
export function testSentence(test: NonNullable<GraphicsView['test']>): string {
  return `With ${test.model}: graphics ${speed(test.graphics)}, processor ${speed(test.processor)}.`
}
