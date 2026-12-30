import { execSync } from 'node:child_process'

/**
 * Run npm and return what it printed. On Windows npm is a batch file, which
 * only a shell can start, so the words in `args` must need no quoting.
 */
export function npm(args, options) {
  const odd = args.find((arg) => !/^[\w.=-]+$/.test(arg))
  if (odd !== undefined) throw new Error(`Not a plain word for npm: ${odd}`)
  return execSync(['npm', ...args].join(' '), options)
}
