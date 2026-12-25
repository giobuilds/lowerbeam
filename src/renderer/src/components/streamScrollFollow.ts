/** Scroll geometry only, so the same logic can be tested without a WebView. */
interface ScrollSurface {
  scrollTop: number
  readonly scrollHeight: number
  readonly clientHeight: number
}

const EPSILON = 1
const MOVE_EPSILON = 0.25
const bottom = (el: ScrollSurface): number => Math.max(0, el.scrollHeight - el.clientHeight)
const top = (el: ScrollSurface): number => Math.max(0, Math.min(el.scrollTop, bottom(el)))

/**
 * Follow only while the reader wants to follow. Upward intent pauses before
 * the browser applies the wheel scroll, and upward movement pauses even if
 * only a few pixels from the bottom. Programmatic scrolling records the
 * resulting position immediately, so a delayed scroll event can't re-pin
 * a reader who has just asked to go up.
 */
export class StreamScrollFollow {
  following = true
  private lastTop: number | null = null

  /** A newly opened conversation, a new send, or the Jump to latest button. */
  follow(el: ScrollSurface): void {
    this.following = true
    el.scrollTop = bottom(el)
    this.lastTop = top(el)
  }

  /** Positive is downward. Never prevent the browser's native scrolling. */
  intent(el: ScrollSurface, direction: number): void {
    if (direction < 0 && bottom(el) > EPSILON) {
      this.following = false
    } else if (direction > 0 && bottom(el) - top(el) <= EPSILON) {
      this.follow(el)
    }
  }

  /** Scrollbar, keyboard, touch, or the browser applying a wheel gesture. */
  observedScroll(el: ScrollSurface): void {
    const current = top(el)
    if (this.movedUp(el)) {
      this.following = false
    } else if (this.lastTop !== null && current > this.lastTop + MOVE_EPSILON && bottom(el) - current <= EPSILON) {
      this.following = true
    }
    this.lastTop = current
  }

  /** Run after a streamed message changes the document height. */
  contentChanged(el: ScrollSurface): void {
    if (!this.following) return
    // A DOM update may win the race with the native scroll event. Inspect
    // the actual position before writing. A shrinking document can clamp
    // scrollTop down to its new bottom; that is not upward user input.
    if (this.movedUp(el)) {
      this.following = false
      this.lastTop = top(el)
      return
    }
    this.follow(el)
  }

  private movedUp(el: ScrollSurface): boolean {
    return this.lastTop !== null && top(el) < Math.min(this.lastTop, bottom(el)) - MOVE_EPSILON
  }
}
