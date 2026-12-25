import assert from 'node:assert/strict'
import { StreamScrollFollow } from '../../src/renderer/src/components/streamScrollFollow.js'

const viewport = (height = 1000, client = 400) => ({
  scrollTop: 0, scrollHeight: height, clientHeight: client
})
const el = viewport()
const follow = new StreamScrollFollow()

follow.contentChanged(el)
assert.equal(follow.following, true)
assert.equal(el.scrollTop, 600)
el.scrollHeight += 40
follow.contentChanged(el)
assert.equal(el.scrollTop, 640)

// The old near-bottom threshold ignored a small upward wheel event. It
// must pause immediately, before the next render or native scroll event.
follow.intent(el, -2)
assert.equal(follow.following, false)
el.scrollHeight += 5
follow.contentChanged(el)
assert.equal(el.scrollTop, 640)
// A delayed scroll from the old programmatic write must not re-pin it.
follow.observedScroll(el)
assert.equal(follow.following, false)
el.scrollTop -= 5
follow.observedScroll(el)
assert.equal(follow.following, false)
for (let i = 0; i < 100; i++) {
  el.scrollHeight += 10
  follow.contentChanged(el)
}
assert.equal(el.scrollTop, 635)
el.scrollTop = 1000
follow.observedScroll(el)
assert.equal(follow.following, false, 'moving down, but not to the bottom')
el.scrollTop = el.scrollHeight - el.clientHeight
follow.observedScroll(el)
assert.equal(follow.following, true)
el.scrollHeight += 50
follow.contentChanged(el)
assert.equal(el.scrollTop, 1695)

// Dragging the scrollbar / keyboard / touch does not need a wheel event.
el.scrollTop -= 1
follow.observedScroll(el)
assert.equal(follow.following, false)
el.scrollHeight += 50
follow.contentChanged(el)
assert.equal(el.scrollTop, 1694)

// User can explicitly resume when they want to see the newest text.
follow.follow(el)
assert.equal(follow.following, true)
assert.equal(el.scrollTop, 1745)
// The render can happen before the native scroll event. Respect the actual
// scrollTop even if the event that would have paused us hasn't arrived.
el.scrollTop = 1200
el.scrollHeight += 20
follow.contentChanged(el)
assert.equal(follow.following, false)
assert.equal(el.scrollTop, 1200)
follow.follow(el)
assert.equal(el.scrollTop, 1765)
assert.equal(follow.following, true)

// Shrinking content / a larger viewport clamps the old position, and that
// programmatic change of geometry is not interpreted as upward user intent.
el.scrollHeight = 600
el.scrollTop = 200
follow.contentChanged(el)
assert.equal(follow.following, true)
assert.equal(el.scrollTop, 200)
// Pausing at the bottom (wheel event not yet applied) then intentionally
// going down at the bottom also resumes, even without a scroll event.
follow.intent(el, -1)
assert.equal(follow.following, false)
follow.intent(el, 1)
assert.equal(follow.following, true)
assert.equal(el.scrollTop, 200)

const short = viewport(200, 400)
const shortFollow = new StreamScrollFollow()
shortFollow.contentChanged(short)
shortFollow.intent(short, -20)
assert.equal(shortFollow.following, true, 'no scrollable history yet')
short.scrollHeight = 800
shortFollow.contentChanged(short)
assert.equal(short.scrollTop, 400)

console.log('26 assertions passed')
