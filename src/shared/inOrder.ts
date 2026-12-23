/**
 * Tasks run one at a time in the order they were handed in, each once the one
 * before has settled, whether it succeeded or not.
 */
export function inOrder(): <T>(task: () => Promise<T>) => Promise<T> {
  let last: Promise<unknown> = Promise.resolve()
  return (task) => {
    const run = last.then(task, task)
    last = run.catch(() => {})
    return run
  }
}
