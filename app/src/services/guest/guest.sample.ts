import type { GuestCatalog, GuestClient, GuestFile } from "./guest.type"

const id = (n: number) => n.toString(16).padStart(2, "0").repeat(32)

const CATALOGS: GuestCatalog[] = [
  {
    id: id(5),
    name: "World Documentary Archive",
    description: "Films and recordings in the public domain",
    contact: "takedown@example.org",
    homepage: "https://example.org",
    languages: ["en", "vi"],
    files: 4208,
    bytes: 7.6e9,
    downloads: "whole",
  },
  {
    id: id(3),
    name: "Historical Maps Collection",
    description: null,
    contact: "maps@example.org",
    homepage: null,
    languages: ["fr"],
    files: 12_450,
    bytes: 1.42e10,
    downloads: "none",
  },
]

const FILES: GuestFile[] = [
  ["reels/Harbour life, reel 1.mp4", "CC-BY-4.0", 1.4e9, "Harbour Museum"],
  ["reels/Harbour life, reel 2.mp4", "CC-BY-4.0", 1.6e9, "Harbour Museum"],
  ["Transcripts, 1962 to 1988.pdf", "public-domain", 4.6e7, null],
].map(([path, license, size, attribution], i) => ({
  catalog: id(5),
  content: id(10 + i),
  path: path as string,
  title: (path as string).replace(/^.*\/|\.[^.]+$/g, ""),
  license: license as string,
  attribution: attribution as string | null,
  size: size as number,
  offered: i !== 1,
}))

const count = (files: number, bytes: number) => ({ count: files, bytes })

export function sampleGuestClient(): GuestClient {
  const answers = {
    catalogs: () => CATALOGS,
    node: () => ({
      about: { publicKey: id(99), version: "2.1.0", used: 1.32e11, contacts: 47 },
      map: {
        country: "VN",
        countries: { DE: 12, FR: 9, US: 8, NL: 6, JP: 4, BR: 3, VN: 2, ZA: 1 },
        unplaced: 2,
      },
      invite: "kimquy1:bGlicmFyeS1zYW1wbGUtaW52aXRl",
    }),
    health: () => ({
      holders: 21,
      piecesPerGroup: 40,
      checked: 4208,
      spread: {
        enough: count(3871, 7e9),
        below: count(337, 6e8),
        critical: count(0, 0),
        lost: count(0, 0),
        unknown: count(0, 0),
      },
    }),
    catalogFolder: ({ path }: { path: string }) => ({
      folders: path ? [] : [{ name: "reels", files: 2, bytes: 3e9 }],
      files: FILES.filter((file) => file.path.startsWith("reels/") === (path === "reels")),
      next: null,
    }),
    search: ({ text }: { text: string }) =>
      FILES.filter((file) => file.title.toLowerCase().includes(text.toLowerCase())),
  }
  return {
    name: "City Library",
    showsNode: true,
    call: async (method, params) => answers[method](params as never) as never,
    address: (file) => `#${file.content}`,
    watch: () => () => {},
  }
}
