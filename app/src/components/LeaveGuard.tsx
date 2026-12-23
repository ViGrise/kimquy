import { useCallback } from "react"
import { useBeforeUnload, useBlocker } from "react-router"
import { Button, Modal } from "@/components/ui"

/** Asks before a person leaves the page while `active`. */
export function LeaveGuard({
  active,
  title,
  text,
  leave,
  stay,
  leaving,
}: {
  active: boolean
  title: string
  text: string
  /** The names of the buttons. */
  leave: string
  stay: string
  /** Called when the person leaves all the same. */
  leaving?: () => void
}) {
  const blocker = useBlocker(
    ({ currentLocation, nextLocation }) =>
      active && currentLocation.pathname !== nextLocation.pathname,
  )
  useBeforeUnload(
    useCallback(
      (event) => {
        if (active) event.preventDefault()
      },
      [active],
    ),
  )
  if (blocker.state !== "blocked") return null
  return (
    <Modal title={title} close={blocker.reset}>
      <p className='wrap-anywhere'>{text}</p>
      <div className='mt-4 flex flex-wrap justify-end gap-2'>
        <Button
          look='danger'
          onClick={() => {
            leaving?.()
            blocker.proceed()
          }}
        >
          {leave}
        </Button>
        <Button look='main' onClick={blocker.reset}>
          {stay}
        </Button>
      </div>
    </Modal>
  )
}
