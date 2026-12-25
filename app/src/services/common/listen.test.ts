import { afterEach, beforeEach, expect, test, vi } from "vitest"
import { listenToServer } from "./listen"

/** The streams a page opened, which the tests drive. */
let streams: FakeSource[] = []

class FakeSource {
  static OPEN = 1
  static CLOSED = 2
  readyState = 0
  onopen?: () => void
  onmessage?: () => void
  onerror?: () => void
  constructor(readonly url: string) {
    streams.push(this)
  }
  close() {
    this.readyState = 2
  }
  opens() {
    this.readyState = 1
    this.onopen?.()
  }
  breaks(state: number) {
    this.readyState = state
    this.onerror?.()
  }
}

const hide = (hidden: boolean) => {
  vi.spyOn(document, "hidden", "get").mockReturnValue(hidden)
  document.dispatchEvent(new Event("visibilitychange"))
}
const last = () => streams.at(-1) as FakeSource

beforeEach(() => {
  streams = []
  vi.useFakeTimers()
  vi.stubGlobal("EventSource", FakeSource)
})
afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

test("a page looks again at each event, when the stream breaks and when it is back", () => {
  const changed = vi.fn()
  const stop = listenToServer(changed, { told: 60_000, untold: 15_000 })
  last().opens()
  expect(changed).toHaveBeenCalledTimes(0)
  last().onmessage?.()
  expect(changed).toHaveBeenCalledTimes(1)
  last().breaks(0)
  last().breaks(0)
  expect(changed).toHaveBeenCalledTimes(2)
  last().opens()
  expect(changed).toHaveBeenCalledTimes(3)
  // With the stream open it looks rarely by itself.
  vi.advanceTimersByTime(45_000)
  expect(changed).toHaveBeenCalledTimes(3)
  vi.advanceTimersByTime(15_000)
  expect(changed).toHaveBeenCalledTimes(4)
  stop()
  expect(last().readyState).toBe(2)
  vi.advanceTimersByTime(300_000)
  expect(changed).toHaveBeenCalledTimes(4)
})

test("a page without a stream looks by itself, and asks for the stream again", () => {
  const changed = vi.fn()
  const stop = listenToServer(changed, { told: 60_000, untold: 15_000 })
  last().breaks(2)
  vi.advanceTimersByTime(30_000)
  expect(changed).toHaveBeenCalledTimes(2)
  expect(streams.length).toBeGreaterThan(1)
  stop()
})

test("a hidden page holds no connection, and looks as soon as it is shown", () => {
  const changed = vi.fn()
  const stop = listenToServer(changed, { told: 60_000, untold: 15_000 })
  last().opens()
  hide(true)
  expect(last().readyState).toBe(2)
  vi.advanceTimersByTime(300_000)
  expect(changed).toHaveBeenCalledTimes(0)
  hide(false)
  expect(changed).toHaveBeenCalledTimes(1)
  expect(streams).toHaveLength(2)
  stop()
})
