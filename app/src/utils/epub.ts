// Reads EPUB books. A book is an archive of web pages from anyone, so what is
// shown of a page has no scripts, forms, frames or links, and carries its images
// in itself. The frame that shows it runs nothing and calls nobody either way.
import { strFromU8, unzipSync } from "fflate"

/** The most bytes the parts of a book may take unpacked. */
const MOST_UNPACKED = 512 * (1 << 20)

const IMAGES: Record<string, string> = {
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  png: "image/png",
  gif: "image/gif",
  webp: "image/webp",
}

/** Elements that act or load something, or that say how the page behaves. */
const LEFT_OUT =
  "script, style, link, meta, base, iframe, frame, object, embed, form, input, button, select, textarea, audio, video, source, template"

const FRAME_POLICY = "default-src 'none'; img-src data:; style-src 'unsafe-inline'"

const LOOK = `
  :root { color-scheme: light; }
  body { margin: 0 auto; max-width: 42rem; padding: 1.5rem; background: #fff; color: #17211b;
    font: 1.05rem/1.65 Georgia, "Noto Serif", serif; overflow-wrap: anywhere; }
  img, svg { max-width: 100%; height: auto; }
  pre { white-space: pre-wrap; }
  table { border-collapse: collapse; }
  td, th { border: 1px solid #ccc; padding: 0.25rem 0.5rem; }
`

export interface Book {
  /** How many parts it has, in the order they are read. */
  parts: number
  /** Whether it is read from right to left. */
  rtl: boolean
  /** A part as a page of its own. */
  page(part: number): string
}

const parse = (text: string, type: DOMParserSupportedType) =>
  new DOMParser().parseFromString(text, type)

/** `reference` as the file `from` means it, as a path in the archive. */
function resolve(from: string, reference: string): string {
  const path = reference.split(/[#?]/)[0] ?? ""
  const steps = path.startsWith("/") ? [] : from.split("/").slice(0, -1)
  for (const step of path.split("/")) {
    if (step === "..") steps.pop()
    else if (step !== "." && step !== "") steps.push(step)
  }
  try {
    return decodeURIComponent(steps.join("/"))
  } catch {
    return steps.join("/")
  }
}

/** Elements by their name without a namespace prefix, which books write in several ways. */
const named = (root: Document | Element, name: string) => [
  ...root.getElementsByTagNameNS("*", name),
]

function base64(bytes: Uint8Array): string {
  let text = ""
  for (let at = 0; at < bytes.length; at += 0x8000) {
    text += String.fromCharCode(...bytes.subarray(at, at + 0x8000))
  }
  return btoa(text)
}

export function openBook(archive: Uint8Array): Book {
  let unpacked = 0
  const files = unzipSync(archive, {
    filter: (file) => {
      unpacked += file.originalSize
      if (unpacked > MOST_UNPACKED) throw new Error("the book is too large")
      return /\.(xml|opf|x?html?|xht|jpe?g|png|gif|webp)$/i.test(file.name)
    },
  })
  const text = (path: string) => {
    const bytes = files[path]
    if (!bytes) throw new Error(`the book has no ${path}`)
    return strFromU8(bytes)
  }
  const container = parse(text("META-INF/container.xml"), "application/xml")
  const root = named(container, "rootfile")[0]?.getAttribute("full-path") ?? ""
  const about = parse(text(root), "application/xml")
  const items = new Map(
    named(about, "item").map((item) => [
      item.getAttribute("id"),
      resolve(root, item.getAttribute("href") ?? ""),
    ]),
  )
  const spine = named(about, "spine")[0]
  const parts = named(about, "itemref")
    .map((item) => items.get(item.getAttribute("idref")))
    .filter((path): path is string => path !== undefined && files[path] !== undefined)
  if (parts.length === 0) throw new Error("the book has no pages")

  const image = (from: string, reference: string | null) => {
    if (!reference || /^[a-z][a-z0-9+.-]*:/i.test(reference)) return null
    const path = resolve(from, reference)
    const type = IMAGES[path.split(".").at(-1)?.toLowerCase() ?? ""]
    const bytes = files[path]
    return type && bytes ? `data:${type};base64,${base64(bytes)}` : null
  }

  return {
    parts: parts.length,
    rtl: spine?.getAttribute("page-progression-direction") === "rtl",
    page: (part) => {
      const path = parts[part] ?? ""
      let page = parse(text(path), "application/xhtml+xml")
      // Books with a slip in their markup still open as plain HTML.
      if (named(page, "parsererror").length > 0) page = parse(text(path), "text/html")
      const body = named(page, "body")[0]
      if (!body) throw new Error("the page is empty")
      for (const element of body.querySelectorAll(LEFT_OUT)) element.remove()
      for (const element of [body, ...body.querySelectorAll("*")]) {
        for (const { name, value } of [...element.attributes]) {
          const plain = name.toLowerCase()
          const shown = /^(alt|title|dir|lang|colspan|rowspan|width|height|viewbox)$/.test(plain)
          if (/(^|:)(src|href)$/.test(plain) && /^(img|image)$/i.test(element.localName)) {
            const source = image(path, value)
            if (source) element.setAttribute(name, source)
            else element.removeAttribute(name)
          } else if (!shown) {
            element.removeAttribute(name)
          }
        }
      }
      const lang = page.documentElement.getAttribute("lang") ?? ""
      const dir = page.documentElement.getAttribute("dir") ?? body.getAttribute("dir") ?? "auto"
      const shell = parse("<!doctype html><html><head></head><body></body></html>", "text/html")
      shell.documentElement.lang = lang
      shell.body.dir = dir
      const policy = shell.createElement("meta")
      policy.httpEquiv = "Content-Security-Policy"
      policy.content = FRAME_POLICY
      const look = shell.createElement("style")
      look.textContent = LOOK
      shell.head.append(policy, look)
      shell.body.append(...[...body.childNodes].map((node) => shell.importNode(node, true)))
      return `<!doctype html>${shell.documentElement.outerHTML}`
    },
  }
}
