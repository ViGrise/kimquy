import { fileEnding } from "./fileType"

/** How the page shows a file. */
export type ViewKind = "image" | "audio" | "video" | "pdf" | "text" | "epub"

/**
 * The types a page shows, with the media type the browser gets for each. Files
 * come from anyone, so the type follows from this list and never from the file:
 * none of these runs scripts in the page. SVG and HTML do, and are left out.
 */
const TYPES: Record<string, [ViewKind, string]> = {
  jpg: ["image", "image/jpeg"],
  jpeg: ["image", "image/jpeg"],
  png: ["image", "image/png"],
  gif: ["image", "image/gif"],
  webp: ["image", "image/webp"],
  avif: ["image", "image/avif"],
  bmp: ["image", "image/bmp"],
  mp3: ["audio", "audio/mpeg"],
  m4a: ["audio", "audio/mp4"],
  ogg: ["audio", "audio/ogg"],
  opus: ["audio", "audio/ogg"],
  flac: ["audio", "audio/flac"],
  wav: ["audio", "audio/wav"],
  mp4: ["video", "video/mp4"],
  m4v: ["video", "video/mp4"],
  webm: ["video", "video/webm"],
  pdf: ["pdf", "application/pdf"],
  epub: ["epub", "application/epub+zip"],
  txt: ["text", "text/plain"],
  md: ["text", "text/plain"],
  csv: ["text", "text/plain"],
  json: ["text", "text/plain"],
}

const MIB = 1 << 20

/** The largest files a page shows, which hold them in memory whole. */
const LARGEST: Record<ViewKind, number> = {
  image: 64 * MIB,
  audio: 256 * MIB,
  video: 256 * MIB,
  pdf: 256 * MIB,
  epub: 128 * MIB,
  text: 4 * MIB,
}

/** How the page shows the file at `path`, and null when it does not. */
export function viewOf(path: string, size: number): { kind: ViewKind; type: string } | null {
  const known = TYPES[fileEnding(path)]
  if (!known) return null
  const [kind, type] = known
  return size <= LARGEST[kind] ? { kind, type } : null
}
