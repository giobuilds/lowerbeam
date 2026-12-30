/**
 * Reading a path on this computer, for showing it.
 *
 * Windows separates folders with a backslash, and takes a slash too. Elsewhere
 * a backslash is a letter like any other, so it only counts in a path that
 * starts the way Windows paths do.
 */

const WINDOWS = /^([a-z]:[\\/]|\\\\)/i

const parts = (path: string): string[] => path.split(WINDOWS.test(path) ? /[\\/]/ : '/').filter(Boolean)

/** The file or folder a path leads to. */
export function fileName(path: string): string {
  return parts(path).at(-1) ?? path
}

/** The folder something is in, when it has one. */
export function parentName(path: string): string | undefined {
  return parts(path).at(-2)
}

/** The end of a path, for a place too narrow for all of it. */
export function shortPath(path: string): string {
  const all = parts(path)
  // With one folder or none there is nothing to shorten: `/srv` keeps its slash.
  return all.length < 2 ? path : all.slice(-2).join('/')
}

/** Everything before the name, or nothing when there is only a name. */
export function folderOf(path: string): string {
  const cut = Math.max(path.lastIndexOf('/'), WINDOWS.test(path) ? path.lastIndexOf('\\') : -1)
  return cut <= 0 ? '' : path.slice(0, cut)
}
