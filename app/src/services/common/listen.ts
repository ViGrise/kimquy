import { LOOK_AGAIN } from "./client.constant"

/**
 * Calls `changed` when the server of this page tells that it has something else
 * to show, and every while for what it does not tell: after `told` milliseconds
 * with its stream open, and after `untold` without, as when a proxy holds the
 * stream back or too many others listen. A hidden page listens to nothing, since
 * a browser keeps few connections to one address for all its tabs, and looks
 * again as soon as it is shown. Returns how to stop.
 */
export function listenToServer(
  changed: () => void,
  { told, untold }: { told: number; untold: number },
): () => void {
  let events: EventSource | undefined
  let looked = Date.now()
  const look = () => {
    looked = Date.now()
    changed()
  }
  const listen = () => {
    events?.close()
    events = document.hidden ? undefined : new EventSource("/api/events")
    if (!events) return
    events.onmessage = look
    // The stream breaks with the node, and the browser takes it up again by
    // itself: both times the page has something else to show.
    let open: boolean | undefined
    events.onopen = () => {
      if (open === false) look()
      open = true
    }
    events.onerror = () => {
      if (open) look()
      open = false
    }
  }
  const shown = () => {
    listen()
    if (!document.hidden) look()
  }
  const timer = window.setInterval(() => {
    if (document.hidden) return
    const isOpen = events?.readyState === EventSource.OPEN
    // The browser gives up on a stream that an answer such as an error ended.
    if (events?.readyState === EventSource.CLOSED) listen()
    if (Date.now() - looked >= (isOpen ? told : untold)) look()
  }, LOOK_AGAIN)
  listen()
  document.addEventListener("visibilitychange", shown)
  return () => {
    window.clearInterval(timer)
    document.removeEventListener("visibilitychange", shown)
    events?.close()
  }
}
