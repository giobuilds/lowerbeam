/**
 * Draws a stream no faster than the window can show it.
 *
 * A model can send text far more often than a long reply can be drawn. Drawn
 * for every piece, the window falls behind and stops answering. So pieces that
 * arrive together are drawn together, and a draw that took long is followed by
 * twice as long a rest, in which the window does everything else.
 */
export function paced(draw: () => void, gap = 33): { soon: () => void; now: () => void } {
  let timer: ReturnType<typeof setTimeout> | null = null
  let wanted = false
  let drawing = false
  let next = 0

  const schedule = (): void => {
    timer ??= setTimeout(run, Math.max(0, next - performance.now()))
  }
  const run = (): void => {
    timer = null
    if (!wanted) return
    wanted = false
    drawing = true
    const started = performance.now()
    draw()
    // React draws after this returns, so the time is taken once it has.
    setTimeout(() => {
      const ended = performance.now()
      next = Math.max(started + gap, ended + 2 * (ended - started))
      drawing = false
      if (wanted) schedule()
    }, 0)
  }
  return {
    soon: () => {
      wanted = true
      if (!drawing) schedule()
    },
    /** Draw what is waiting at once: the end of a stream is never late or lost. */
    now: () => {
      if (timer) clearTimeout(timer)
      timer = null
      if (!wanted) return
      wanted = false
      draw()
    }
  }
}
