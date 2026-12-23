/** Length of the file of a recovery key, in bytes. */
const KEY_BYTES = 64
/** Most bytes of a request to own a catalog. */
const MOST_REQUEST_BYTES = 256 * 1024

/** What a person hands to the node. */
export type GivenKind = "key" | "request"

/**
 * What a file holds, in base64; undefined when it cannot be of its kind, which
 * its length or its beginning shows. The node checks the rest.
 */
export async function readGiven(file: File, kind: GivenKind): Promise<string | undefined> {
  const fits = kind === "key" ? file.size === KEY_BYTES : file.size <= MOST_REQUEST_BYTES
  if (!fits) return undefined
  const bytes = new Uint8Array(await file.arrayBuffer())
  // A request is a map in CBOR, whose first byte begins with the bits 101.
  if (kind === "request" && (bytes[0] ?? 0) >> 5 !== 5) return undefined
  return btoa(Array.from(bytes, (byte) => String.fromCharCode(byte)).join(""))
}

/** Has the browser save `data`, in base64, as a file. */
export function saveBase64(name: string, data: string) {
  const bytes = Uint8Array.from(atob(data), (char) => char.charCodeAt(0))
  const link = document.createElement("a")
  link.href = URL.createObjectURL(new Blob([bytes], { type: "application/octet-stream" }))
  link.download = name
  link.click()
  // The browser reads the file after the click returned.
  window.setTimeout(() => URL.revokeObjectURL(link.href), 60_000)
}

/** `name` without the characters that systems refuse in a file name. */
export const asFileName = (name: string) => name.replace(/[\\/:*?"<>|]+/g, "-")

/** Whether nobody on the way to `address` can read what goes there. */
export function isPrivateWay(address: string): boolean {
  const { protocol, hostname } = new URL(address)
  return (
    protocol === "https:" ||
    hostname === "localhost" ||
    hostname === "[::1]" ||
    /^127(\.\d+){3}$/.test(hostname)
  )
}
