/** Most bytes of a key or a request that a person hands to the node. */
const MOST_BYTES = 256 * 1024

/** What a file holds, in base64. */
export async function readBase64(file: File): Promise<string> {
  if (file.size > MOST_BYTES) throw new Error(`${file.name} is too large`)
  const bytes = new Uint8Array(await file.arrayBuffer())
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
