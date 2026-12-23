import type { ReactNode } from "react"

/** A line of a list of facts. */
export const Fact = ({ name, children }: { name: string; children: ReactNode }) => (
  <>
    <dt className='text-muted'>{name}</dt>
    <dd className='wrap-anywhere'>{children}</dd>
  </>
)
