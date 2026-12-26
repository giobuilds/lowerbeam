/** The person pressed Stop. Not a failure, so it is never shown as one. */
export class Stopped extends Error {
  constructor() {
    super('Stopped.')
  }
}

/**
 * Wait for `work`, or for Stop, whichever comes first.
 *
 * Work that cannot be called back, such as a search already sent, goes on by
 * itself and its result is dropped. The person is not kept waiting for it.
 */
export function untilStopped<T>(work: Promise<T>, signal: AbortSignal): Promise<T> {
  return new Promise((resolve, reject) => {
    const stop = (): void => reject(new Stopped())
    if (signal.aborted) stop()
    else signal.addEventListener('abort', stop, { once: true })
    work.then(resolve, reject).finally(() => signal.removeEventListener('abort', stop))
  })
}
