import { useNodeNames } from "@/services/node/node.hook"

/** The start of a public key, which tells nodes apart. */
export const shortKey = (key: string) => key.slice(0, 12)

/**
 * A node by the name it gives itself, always with the start of its key: any
 * node may take any name.
 */
export function NodeName({ publicKey }: { publicKey: string }) {
  const name = useNodeNames()[publicKey]
  return (
    <span className='inline-flex min-w-0 flex-wrap items-baseline gap-x-2' title={publicKey}>
      {name && (
        <bdi dir='auto' className='font-semibold wrap-anywhere'>
          {name}
        </bdi>
      )}
      <code className={name ? "text-xs text-muted" : undefined}>{shortKey(publicKey)}</code>
    </span>
  )
}
