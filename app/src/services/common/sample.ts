// Made-up answers, for work on the pages without a node.
import type { FolderPage, StoredFile } from "@/services/catalogs/catalogs.type"
import type { FileRoot, FolderPlace } from "@/services/files/files.type"
import type {
  Catalog,
  FileHealth,
  Holder,
  MapNode,
  NetworkMap,
  Place,
  Status,
} from "@/services/node/node.type"
import type { Changed, Option, OptionValue } from "@/services/options/options.type"
import type { Browsed } from "@/services/paths/paths.type"
import type { FolderInside } from "@/services/publishing/publishing.type"
import type { FileTransfer, Flow, TransferDetails } from "@/services/transfers/transfers.type"
import type { Calls, Client } from "./client.type"
import { sampleSocket } from "./sample.terminal"

const now = () => Math.floor(Date.now() / 1000)
/** Stands for a key or a request, in base64. */
const KEY = btoa("a made-up key")

const id = (n: number) => n.toString(16).padStart(2, "0").repeat(32)

const catalog = (
  n: number,
  name: string,
  entries: number,
  used: number,
  quota: number,
  published = false,
  kind: Catalog["kind"] = "content",
): Catalog => ({
  id: id(n),
  name,
  kind,
  entries,
  quota: quota * 1e9,
  used: used * 1e9,
  filesHeld: Math.round(entries * 0.6),
  waiting: n === 1 ? 2 : 0,
  published,
  followed: !published,
})

const catalogs = [
  catalog(1, "Public Domain Library", 124_820, 62.1, 200),
  catalog(2, "Open Research Papers", 42_190, 31.6, 100),
  catalog(3, "Historical Maps Collection", 12_450, 14.2, 50),
  catalog(4, "Scientific Image Collection", 86_412, 12.9, 100),
  catalog(5, "World Documentary Archive", 4208, 7.6, 50),
  catalog(6, "Delta field recordings", 318, 3.1, 0, true),
  catalog(7, "Catalogs we recommend", 2, 0, 0, true, "directory"),
]
const LIVE = [40, 39, 38, 34, 21, 12]
const HOLDER_COUNTRIES = ["VN", "DE", "US", "NL", "JP", "FR", "BR", "VN", "CA", "DE", "IN"]

function status(n: number): Status {
  const live = LIVE[n - 1] ?? 40
  const giving = live === 34 ? 41 : Math.max(live, live > 36 ? 44 : live)
  const holders: Holder[] = Array.from({ length: giving }, (_, i) => ({
    publicKey: id(100 + i),
    thisNode: i === 0,
    space: 1e11,
    country: HOLDER_COUNTRIES[i % HOLDER_COUNTRIES.length] ?? null,
    network: null,
    standing: "proven",
    answered: true,
    provenSince: now() - 86_400 * i,
    declaredCountry: HOLDER_COUNTRIES[i % HOLDER_COUNTRIES.length] ?? null,
    route:
      i % 7 === 3
        ? { address: null, relay: "https://relay.example.org/" }
        : { address: `198.51.100.${10 + i}`, relay: null },
  }))
  const { entries: files = 0, used = 0 } = catalogs[n - 1] ?? {}
  // The largest catalog is still being checked.
  const checked = n === 1 ? Math.round(files * 0.12) : files
  const lacking = live >= 36 ? 0 : live === 34 ? 1204 : files
  const critical = live < 17 ? files : Math.round(lacking * 0.08)
  const part = (count: number) => ({ count, bytes: Math.round((count / files) * used * 4) })
  const file = (path: string, pieces: number): FileHealth => ({
    content: id(7),
    path,
    live: pieces,
    target: 36,
    needed: 10,
  })
  return {
    holders,
    files,
    checked,
    piecesPerGroup: 40,
    belowTarget: lacking,
    needsSource: 0,
    spread: {
      enough: part(checked - lacking),
      below: part(lacking - critical),
      critical: part(critical),
      lost: part(0),
      unknown: part(0),
    },
    weakest: file("reels/harbour-1.mp4", live),
    listed: lacking
      ? ["reels/harbour-1.mp4", "sound/voices.flac", "maps/delta.tif"].map((path, i) =>
          file(path, Math.min(35, live + i)),
        )
      : [],
  }
}

const TRANSFERS: [Flow, string, number, number, number | null, number, number, number, boolean][] =
  [
    ["reading", "reels/Harbour life, reel 1.mp4", 5, 1.4e9, 0.62, 6.2e6, 0, 6, false],
    ["holding", "maps/Mekong delta, 1902.tif", 3, 3.8e8, 0.18, 2.1e6, 0, 3, false],
    ["holding", "plates/Orchids of Annam.tar", 4, 2.2e12, 0.41, 3.4e6, 1.1e6, 8, true],
    ["holding", "plates/Coral survey, 1931.zip", 4, 9.1e8, 0.07, 1.2e6, 3e5, 4, true],
    ["serving", "books/Complete botany, volume 4.pdf", 1, 8.6e7, null, 0, 1.8e6, 2, false],
    ["serving", "papers/Sea level records.pdf", 2, 1.2e7, null, 0, 6.4e5, 1, false],
    ["seeding", "sound/Voices of the delta.flac", 6, 8.2e8, null, 0, 2.6e6, 5, false],
  ]
const started = now()

/** Transfers that go on while the page shows them. */
function transfers(): FileTransfer[] {
  const seconds = now() - started
  return TRANSFERS.map(([flow, path, from, bytes, share, down, up, peers, healing], i) => {
    const sway = 1 + Math.sin(seconds + i) * 0.1
    const all = Math.ceil(bytes / 84e6)
    const done = Math.min(all, Math.floor(all * (share ?? 0) + (down * seconds) / 84e6))
    return {
      content: id(40 + i),
      flow,
      healing,
      catalog: id(from),
      path,
      size: bytes,
      groups: share === null ? null : { done, all },
      received: down * (300 + seconds),
      sent: up * (300 + seconds),
      down: down * sway,
      up: up * sway,
      left: share === null ? null : ((all - done) * 84e6) / down,
      peers,
      sources: i === 0 ? ["bittorrent"] : [],
    }
  })
}

function transferDetails(content: string): TransferDetails | null {
  const transfer = transfers().find((one) => one.content === content)
  if (!transfer) return null
  const weights = Array.from({ length: transfer.peers }, (_, i) => transfer.peers - i)
  const total = weights.reduce((sum, weight) => sum + weight, 0)
  const cells = Math.min(80, transfer.groups?.all ?? 0)
  const progress = transfer.groups ? (transfer.groups.done / transfer.groups.all) * cells : 0
  return {
    transfer,
    peers: weights.map((weight, i) => {
      const swarm = transfer.flow === "seeding" || (transfer.sources.length > 0 && i > 3)
      const relayed = !swarm && i % 3 === 1
      return {
        publicKey: swarm ? null : id(100 + i),
        route: relayed
          ? { address: null, relay: "https://relay.example.org/" }
          : { address: `${swarm ? "203.0.113" : "198.51.100"}.${20 + i * 7}`, relay: null },
        country: relayed ? null : (HOLDER_COUNTRIES[i] ?? null),
        client: swarm ? "qBittorrent 5.1.2" : null,
        received: (transfer.received * weight) / total,
        sent: (transfer.sent * weight) / total,
        down: (transfer.down * weight) / total,
        up: (transfer.up * weight) / total,
      }
    }),
    cells: Array.from({ length: cells }, (_, i) =>
      Math.round(Math.max(0, Math.min(1, progress - i)) * 100),
    ),
  }
}

const CONTACTS = { VN: 9, DE: 11, US: 8, NL: 6, FR: 4, JP: 3, SG: 2, BR: 1 }

/** Cities of the sample nodes, the first of each country being the most common. */
const CITIES: Record<string, [string, number, number][]> = {
  VN: [
    ["Ho Chi Minh City", 10.82, 106.63],
    ["Hanoi", 21.03, 105.85],
    ["Da Nang", 16.07, 108.22],
  ],
  DE: [
    ["Frankfurt", 50.11, 8.68],
    ["Berlin", 52.52, 13.41],
    ["Munich", 48.14, 11.58],
  ],
  US: [
    ["Ashburn", 39.04, -77.49],
    ["San Jose", 37.34, -121.89],
    ["Chicago", 41.88, -87.63],
  ],
  NL: [["Amsterdam", 52.37, 4.9]],
  FR: [
    ["Paris", 48.86, 2.35],
    ["Marseille", 43.3, 5.37],
  ],
  JP: [
    ["Tokyo", 35.68, 139.69],
    ["Osaka", 34.69, 135.5],
  ],
  SG: [["Singapore", 1.35, 103.82]],
  BR: [["São Paulo", -23.55, -46.63]],
}

function placeIn(country: string | null, n: number): Place | null {
  const cities = CITIES[country ?? ""]
  const found = cities?.[n % cities.length]
  return found ? { city: found[0], latitude: found[1], longitude: found[2] } : null
}

function networkMap(cities: boolean): NetworkMap {
  const placed = (country: string | null, n: number) => (cities ? placeIn(country, n) : null)
  const nodes = new Map<string, MapNode>()
  for (const { content } of transfers()) {
    for (const peer of transferDetails(content)?.peers ?? []) {
      const key = peer.publicKey ?? peer.route?.address ?? ""
      const known = nodes.get(key)
      nodes.set(key, {
        id: key,
        route: peer.route,
        country: peer.country,
        place: placed(peer.country, nodes.size),
        contact: !!peer.publicKey,
        files: (known?.files ?? 0) + 1,
        down: (known?.down ?? 0) + peer.down,
        up: (known?.up ?? 0) + peer.up,
      })
    }
  }
  Object.entries(CONTACTS).forEach(([country, count], at) => {
    for (let i = 0; i < count; i++) {
      const key = id(150 + at * 12 + i)
      const route = { address: `192.0.2.${at * 12 + i}`, relay: null }
      const place = placed(country, i)
      nodes.set(key, { id: key, route, country, place, contact: true, files: 0, down: 0, up: 0 })
    }
  })
  const relays = [{ url: "https://relay.example.org/", country: "SG", place: placed("SG", 0) }]
  return { country: "VN", place: placed("VN", 2), cities, nodes: [...nodes.values()], relays }
}

const option = (
  name: string,
  kind: Option["kind"],
  value: Option["value"],
  about: string,
  {
    origin = "default",
    choices = [],
    fallback = value,
    live = !/^network\.(address|public_network|relays|bind|transport|bridges|transport_command|dht_per_range|local_addresses)$|^web\.|^guest\.listen$/.test(
      name,
    ),
  }: {
    origin?: Option["origin"]
    choices?: string[]
    fallback?: Option["value"]
    live?: boolean
  } = {},
): Option => ({ name, kind, value, about, origin, choices, default: fallback, live, blocked: null })

const startingOptions = (): Option[] => [
  option(
    "network.address",
    "word",
    "public",
    '"relay-only" hides this node\'s IP address behind the relays above.',
    { choices: ["public", "relay-only"] },
  ),
  option(
    "network.public_network",
    "flag",
    true,
    "Whether the node joins the public Kimquy network through the seeds and relays built into the program. Turn it off for a private network.",
  ),
  option("network.name", "text", null, "A name others see beside this node's key."),
  option(
    "network.relays",
    "list",
    ["https://relay.example.org"],
    "Relays for peers that cannot connect directly.",
    { origin: "node", fallback: ["https://relay.kimquy.org/"] },
  ),
  option(
    "network.seeds",
    "list",
    ["kimquy1:bGlicmFyeQ", "kimquy1:c2Nob29s-away"],
    "Seeds to join through, in addition to the seeds of the public network.",
  ),
  option("network.bind", "address", "0.0.0.0:4433", "The UDP port peers reach this node on.", {
    origin: "node",
    fallback: null,
  }),
  option(
    "storage.quota",
    "size",
    0,
    "Space for each followed catalog; 0 holds nothing and keeps it searchable and readable.",
  ),
  option(
    "storage.pin",
    "word",
    "none",
    '"full" keeps every file whole, as ordinary files, within the quota.',
    { choices: ["none", "full"] },
  ),
  {
    ...option(
      "web.terminal",
      "flag",
      true,
      "Whether people with the access token may open a shell of this machine in the web interface.",
      { origin: "node", fallback: false, live: true },
    ),
    onMachine: true,
  },
  option(
    "guest.listen",
    "address",
    null,
    "Serves a page for guests here, who need no access token.",
  ),
  option("guest.show", "flag", false, "Whether guests see a catalog."),
  option("guest.downloads", "word", "whole", "Which files guests may download.", {
    choices: ["none", "whole", "all"],
  }),
  option(
    "guest.show_node",
    "flag",
    false,
    "Whether guests see the ID, space and contacts of this node.",
  ),
  option(
    "guest.show_map",
    "flag",
    false,
    "Whether guests see the countries of the nodes it knows.",
  ),
  option("guest.show_invite", "flag", false, "Whether guests see the invite of this node."),
  option("guest.total_rate", "size", 0, "Bytes per second of all downloads of guests together."),
  option("guest.download_rate", "size", 0, "Bytes per second of each download."),
  option("guest.downloads_at_once", "count", 8, "How many downloads may run side by side."),
  option("updates.lock", "flag", true, "Whether files a catalog adds wait until you approve them."),
  option(
    "sharing.reads",
    "flag",
    true,
    "Whether other nodes may fetch the files this node read. They can then see which.",
  ),
  option("files.folders", "list", [], "Other folders whose files you can manage here."),
  option("sharing.cache", "size", 10_737_418_240, "Disk for those files; 0 keeps none."),
  option("serve.upload_rate", "size", 0, "What the node serves in total."),
  option(
    "serve.ban_time",
    "seconds",
    600,
    "Seconds a peer is banned for malformed messages or too many requests; 0 bans nobody.",
  ),
  option("healing.enabled", "flag", true, "Whether the node rebuilds lost shards."),
  option("ip_data.city", "flag", false, "Whether the map places nodes by city."),
  option("bittorrent.seed", "flag", false, "Whether the node seeds the torrents of what it keeps."),
  option(
    "sources.bittorrent.enabled",
    "flag",
    false,
    "Off by default, because a swarm shows this node's IP address.",
  ),
]

/** Answers that remember the options changed, as a node does. */
function sampleAnswers(): { [M in keyof Calls]: (params: Calls[M][0]) => Calls[M][1] } {
  let options = startingOptions()
  const disk = sampleDisk()
  const signed = { signed: true } as const
  const live: Changed = { effect: "live", restart: [] }
  return {
    state: () => ({
      node: { state: "running", external: false },
      store: "/home/library/kimquy/store",
      config: "/home/library/kimquy/kimquy.toml",
      version: "sample data",
    }),
    overview: () => ({
      publicKey: id(99),
      invite: `kimquy1:${"c2FtcGxl".repeat(30)}`,
      contacts: 47,
      contactCountries: CONTACTS,
      proven: 61,
      catalogs,
      activity: [
        { time: now() - 120, catalog: id(4), event: "rebuilt", count: 6, text: null },
        { time: now() - 840, catalog: id(2), event: "fetched", count: 128, text: null },
        { time: now() - 1560, catalog: id(5), event: "holdersLost", count: 1, text: null },
        { time: now() - 9000, catalog: id(6), event: "published", count: 12, text: null },
      ],
      weak: [],
      newerRelease: "9.0.0",
    }),
    fileTransfers: ({ with: peer }) =>
      transfers().filter(
        (one) =>
          !peer ||
          transferDetails(one.content)?.peers.some(
            (other) => (other.publicKey ?? other.route?.address) === peer,
          ),
      ),
    names: () => ({
      names: {
        [id(100)]: "Thư viện Đà Nẵng",
        [id(103)]: "Amsterdam City Library",
        [id(105)]: "Bibliothèque de Marseille",
        [id(120)]: "Reading room",
        [id(130)]: "Kimquy seed",
      },
      more: false,
    }),
    seeds: () => {
      const added = options.find((one) => one.name === "network.seeds")?.value
      return [
        ...(Array.isArray(added) ? added : []).map((seed, i) => ({
          seed,
          builtIn: false,
          nodes: [
            {
              publicKey: id(120 + i),
              route: { address: `198.51.100.${80 + i}`, relay: null },
              country: "DE",
              // A sample invite that ends in "away" leads to a node that is gone.
              answered: !seed.endsWith("away"),
            },
          ],
        })),
        {
          seed: "seeds.kimquy.org",
          builtIn: true,
          nodes: [
            {
              publicKey: id(130),
              route: { address: "203.0.113.9", relay: null },
              country: "SG",
              answered: true,
            },
            {
              publicKey: id(131),
              route: { address: null, relay: "https://relay.example.org/" },
              country: null,
              answered: true,
            },
          ],
        },
      ]
    },
    networkMap: () =>
      networkMap(options.some((one) => one.name === "ip_data.city" && one.value === true)),
    fileTransfer: ({ content }) => transferDetails(content),
    status: ({ catalog }) => status(Number.parseInt(catalog.slice(0, 2), 16)),
    files: () => ({ files: FILES, next: null }),
    catalogFolder: ({ path = "" }) => folderPage(path),
    listed: () => [
      {
        id: id(21),
        name: "Global Climate Observation Dataset",
        description: "Daily station records since 1880",
        languages: ["en"],
        homepage: null,
        directory: "Open data directory",
        followed: false,
      },
      {
        id: id(22),
        name: "Open Source Software Archive",
        description: "Release archives of open source projects",
        languages: ["en"],
        homepage: null,
        directory: "Open data directory",
        followed: false,
      },
    ],
    search: ({ text }) =>
      ["Harbour life, reel 1", "Harbour map, 1902"].map((title, i) => ({
        kind: "file",
        catalog: id(5 - i * 2),
        content: id(10 + i),
        title: `${title} (${text})`,
        path: i ? "maps/harbour.tif" : "reels/harbour-1.mp4",
        license: "CC-BY-4.0",
        mediaType: "video/mp4",
        size: 1.4e9,
      })),
    options: () => options,
    setOptions: ({ options: changed }) => {
      options = options.map((option) =>
        option.name in changed
          ? {
              ...option,
              value: (changed[option.name] as OptionValue) ?? option.default,
              origin: changed[option.name] === null ? "default" : "node",
            }
          : option,
      )
      const restart = options.filter((o) => o.name in changed && !o.live).map((o) => o.name)
      return { effect: restart.length ? "restartNeeded" : "live", restart }
    },
    checkOptions: ({ options: typed }) => {
      const wrong = Object.entries(typed).find(
        ([name, value]) =>
          typeof value === "string" && options.find((o) => o.name === name)?.kind === "count",
      )
      const error = wrong ? `${wrong[0]} must be a whole number of at least 1` : null
      return { ok: !error, error }
    },
    restart: () => ({ effect: "restarting", restart: [] }),
    configText: () => ({
      path: "/home/library/kimquy/kimquy.toml",
      text: '[network]\nbind = "0.0.0.0:4433"\nrelays = ["https://relay.example.org"]\n\n[storage]\nquota = "500 GiB"\n',
    }),
    checkConfig: ({ text }) =>
      /^\s*\[[^\]\n]*$/m.test(text)
        ? { ok: false, error: "invalid configuration: TOML parse error: unclosed table header" }
        : { ok: true, error: null },
    writeConfig: () => ({ effect: "restartNeeded", restart: ["network.bind"] }),
    follow: () => live,
    unfollow: () => live,
    details: ({ catalog }) => {
      const shown = catalogs.find((c) => c.id === catalog)
      return {
        name: shown?.name ?? "",
        contact: "takedown@example.org",
        description: "Interviews and songs recorded along the river",
        homepage: "https://example.org",
        languages: ["en"],
        signers: [
          {
            key: id(60),
            label: "owner",
            owner: true,
            thisNode: !!shown?.published,
            published: true,
          },
          { key: id(61), label: "Reading room", owner: false, thisNode: false, published: false },
        ],
        owned: !!shown?.published,
      }
    },
    entries: () => ({
      total: 2,
      entries: [
        { id: id(1), name: "Public Domain Library", about: "Books whose copyright has expired" },
        { id: id(3), name: "Historical Maps Collection", about: null },
      ],
    }),
    signerKey: () => ({ key: id(62) }),
    editCatalog: () => signed,
    addSigner: () => signed,
    revokeSigner: () => signed,
    review: () => ({
      version: id(70),
      total: 2,
      files: [
        {
          content: id(71),
          path: "new/atlas.pdf",
          title: "Atlas",
          license: "CC0-1.0",
          size: 4.1e7,
          replaces: "maps/atlas.pdf",
        },
        {
          content: id(72),
          path: "new/viewer.exe",
          title: "Viewer",
          license: "CC0-1.0",
          size: 9e6,
          replaces: null,
        },
      ],
    }),
    approve: ({ files }) => ({ approved: files?.length ?? 2 }),
    requestOwner: ({ recoveryOut }) => ({
      key: id(63),
      request: KEY,
      recoveryKey: recoveryOut ? null : KEY,
    }),
    transferOwner: () => signed,
    recoverCatalog: ({ recoveryOut }) => ({ ...signed, recoveryKey: recoveryOut ? null : KEY }),
    listCatalog: () => signed,
    unlistCatalog: () => signed,
    block: () => signed,
    unblock: () => signed,
    unpublishFile: () => signed,
    createCatalog: ({ recovery, recoveryOut }) => ({
      id: id(8),
      recoveryKey: recovery || recoveryOut ? null : KEY,
    }),
    publishFile: () => ({ content: id(9) }),
    checkArrivals: ({ files }) => files.map(() => "free"),
    openUpload: ({ key }) => ({ id: key, here: 0 }),
    dropUpload: () => ({}),
    finishUploads: ({ to, files }) => {
      const at = "catalog" in to ? null : "publishFolder" in to ? to.publishFolder : to.folder
      for (const { name, size } of at ? files : []) {
        disk.add([at?.path, at?.folder, name].filter(Boolean).join("/"), size)
      }
      return { job: String(files.length) }
    },
    uploadJob: ({ job }) => ({
      files: Array.from({ length: Number(job) }, () => ({ content: id(9) })),
    }),
    folders: () => [
      {
        path: "/home/library/publish",
        into: "",
        catalog: id(6),
        error: null,
        published: 318,
        waiting: { total: 0, first: [] },
        pending: { total: 2, first: ["new/reel-9.mp4", "new/notes.pdf"] },
        left: { total: 0, first: [] },
        skipped: { total: 0, first: [] },
      },
    ],
    keys: () => ({
      nodeKey: "/home/library/kimquy/store/node.key",
      catalogs: [
        {
          id: id(6),
          name: "Delta field recordings",
          role: "owner",
          key: id(60),
          folder: `/home/library/kimquy/store/keys/${id(6)}`,
          recovery: { key: id(64), file: "/home/library/recovery.key", checked: null },
        },
        {
          id: id(2),
          name: "Open Research Papers",
          role: "signer",
          key: id(61),
          folder: `/home/library/kimquy/store/keys/${id(2)}`,
          recovery: null,
        },
      ],
    }),
    checkRecoveryKey: () => ({ checked: true }),
    browse: ({ path }) => browsed(path),
    folderInside: ({ path }) => insidePublish(path),
    declareLicense: () => ({ files: 1, folders: 0, sidecars: { total: 0, first: [] } }),
    addFolder: () => live,
    placeFolder: () => live,
    removeFolder: () => live,
    terminal: () => ({
      enabled: new URLSearchParams(window.location.search).get("terminal") !== "off",
      config: "/home/library/kimquy/kimquy.toml",
    }),
    fileRoots: () => ROOTS,
    listFiles: ({ root, path = "" }) => disk.list(root, path),
    makeFolder: ({ root, path }) => disk.add(`${root}/${path}`, null),
    renameFile: ({ root, path, name }) => {
      const from = `${root}/${path}`
      disk.move(from, `${from.slice(0, from.lastIndexOf("/"))}/${name}`)
    },
    measureFiles: ({ root, paths }) => disk.measure(paths.map((path) => `${root}/${path}`)),
    moveFiles: ({ root, paths, to }) => {
      for (const path of paths) disk.move(`${root}/${path}`, disk.into(to, path))
      return { job: String(paths.length) }
    },
    deleteFiles: ({ root, paths }) => {
      for (const path of paths) disk.remove(`${root}/${path}`)
      return { job: String(paths.length) }
    },
  }
}

const PUBLISH = "/home/library/publish"
const EXCHANGE = "/media/usb/exchange"

const ROOTS: FileRoot[] = [
  {
    path: PUBLISH,
    publishes: { catalog: id(6), name: "Delta field recordings", into: "", onDelete: "keep" },
    error: null,
  },
  { path: EXCHANGE, publishes: null, error: null },
]

/** Files and folders by their full paths, which change as the person changes them. */
function sampleDisk() {
  const files: [path: string, size: number | null][] = [
    [`${PUBLISH}/new/notes.pdf`, 2.4e6],
    [`${PUBLISH}/new/reel-9.mp4`, 1.1e9],
    [`${PUBLISH}/empty`, null],
    [`${EXCHANGE}/scans/page-1.tif`, 4.8e7],
    [`${EXCHANGE}/scans/page-2.tif`, 5.1e7],
    [`${EXCHANGE}/to sort.txt`, 1200],
    ...FILES.map(({ path, size }): [string, number] => [`${PUBLISH}/${path}`, size]),
  ]
  /** The size of each file; null for a folder. */
  let sizes = new Map<string, number | null>()
  const add = (path: string, size: number | null) => {
    const parts = path.split("/")
    for (let i = 2; i < parts.length; i++) {
      const folder = parts.slice(0, i).join("/")
      if (!sizes.has(folder)) sizes.set(folder, null)
    }
    sizes.set(path, size)
  }
  for (const [path, size] of files) add(path, size)
  const isBelow = (path: string, top: string) => path === top || path.startsWith(`${top}/`)
  const isPublished = (path: string) =>
    isBelow(path, PUBLISH) && !isBelow(path, `${PUBLISH}/new`) && sizes.get(path) !== null
  return {
    add,
    into: ({ root, folder }: FolderPlace, path: string) =>
      [root, folder, path.split("/").pop()].filter(Boolean).join("/"),
    move: (from: string, to: string) => {
      sizes = new Map(
        [...sizes].map(([path, size]) => [
          isBelow(path, from) ? to + path.slice(from.length) : path,
          size,
        ]),
      )
    },
    remove: (top: string) => {
      sizes = new Map([...sizes].filter(([path]) => !isBelow(path, top)))
    },
    measure: (tops: string[]) => {
      const below = [...sizes].filter(([path]) => tops.some((top) => isBelow(path, top)))
      const inside = below.filter(([, size]) => size !== null)
      return {
        files: inside.length,
        folders: below.length - inside.length,
        bytes: inside.reduce((sum, [, size]) => sum + (size ?? 0), 0),
        published: inside.filter(([path]) => isPublished(path)).length,
      }
    },
    list: (root: string, path: string) => {
      const top = `${root}/${path && `${path}/`}`
      const here = [...sizes]
        .filter(([one]) => one.startsWith(top) && !one.slice(top.length).includes("/"))
        .map(([one, size]) => ({ path: one, name: one.slice(top.length), size }))
        .sort((a, b) => a.name.localeCompare(b.name))
      const changed = now() - 86_400 * 3
      return {
        folders: here.filter((one) => one.size === null).map(({ name }) => ({ name, changed })),
        files: here.flatMap(({ path: one, name, size }) =>
          size === null ? [] : [{ name, size, changed, content: isPublished(one) ? id(9) : null }],
        ),
        next: null,
      }
    },
  }
}

/** A publish folder whose folder `new` waits for licenses. */
function insidePublish(path: string): FolderInside {
  if (path === "new") {
    return {
      license: null,
      folders: [],
      files: ["notes.pdf", "reel-9.mp4"].map((name) => ({
        name,
        license: null,
        by: "publishFolder",
        folder: null,
      })),
      own: 0,
      more: 0,
    }
  }
  return {
    license: null,
    folders: [
      { name: "new", license: null, files: 2, pending: 2, own: 0 },
      { name: "reels", license: "CC-BY-4.0", files: 317, pending: 0, own: 1 },
    ],
    files: [{ name: "atlas.pdf", license: "CC0-1.0", by: "sidecar", folder: null }],
    own: 317,
    more: 0,
  }
}

/** A machine with two folders, a drive and a few files. */
function browsed(path = "/home/library"): Browsed {
  const folders: Record<string, [folders: string[], files: string[]]> = {
    "/": [["home", "media"], []],
    "/home": [["library"], []],
    "/home/library": [["kimquy", "publish"], ["recovery.key"]],
    "/home/library/publish": [["new"], ["atlas.pdf"]],
    "/media": [["usb"], []],
    "/media/usb": [[], ["recovery.key"]],
  }
  let at = path
  while (at !== "/" && !folders[at]) at = at.slice(0, at.lastIndexOf("/")) || "/"
  const [inside, files] = folders[at] ?? [[], []]
  const entry = (name: string) => ({ name, path: `${at === "/" ? "" : at}/${name}` })
  return {
    path: at,
    parent: at === "/" ? null : at.slice(0, at.lastIndexOf("/")) || "/",
    separator: "/",
    folders: inside.map(entry),
    files: files.map(entry),
    more: false,
  }
}

const FILES = [
  ["reels/Harbour life, reel 1.mp4", "CC-BY-4.0", 1.4e9, "whole"],
  ["reels/Harbour life, reel 2.mp4", "CC-BY-4.0", 1.6e9, "pieces"],
  ["sound/1962/Voices of the delta.flac", "CC-BY-4.0", 8.2e8, "no"],
  ["Transcripts, 1962 to 1988.pdf", "public-domain", 4.6e7, "whole"],
  ["tools/reel-viewer.zip", "Apache-2.0", 2.1e6, "no"],
  ["photos/Harbour, 1931.tiff", "public-domain", 9.4e7, "whole"],
  ["data/Tide levels.csv", "CC0-1.0", 3.8e6, "pieces"],
  ["tools/reel-viewer.py", "Apache-2.0", 4.2e4, "no"],
  ["Songs of the delta.epub", "CC-BY-4.0", 5.1e6, "no"],
  ["LICENSE", "CC0-1.0", 7e3, "whole"],
].map(([path, license, bytes, held], i) => ({
  content: id(10 + i),
  path: path as string,
  license: license as string,
  size: bytes as number,
  held: held as "whole",
  pieces: 4,
}))

function folderPage(path: string): FolderPage {
  const inside = path ? `${path}/` : ""
  const below = FILES.filter((file) => file.path.startsWith(inside))
  const rest = (file: StoredFile) => file.path.slice(inside.length).split("/")
  const names = new Set(below.filter((f) => rest(f).length > 1).map((f) => rest(f)[0] ?? ""))
  return {
    folders: [...names].sort().map((name) => {
      const files = below.filter((file) => file.path.startsWith(`${inside}${name}/`))
      return { name, files: files.length, bytes: files.reduce((sum, f) => sum + f.size, 0) }
    }),
    files: below.filter((file) => rest(file).length === 1),
    next: null,
  }
}

export function sampleClient(): Client {
  const answers = sampleAnswers()
  let startsAlong = false
  const desktop = new URLSearchParams(window.location.search).get("as") !== "web"
  return {
    desktop,
    remote: null,
    call: async (method, params) => {
      // Asking nodes takes a while, which the pages show.
      if (method === "seeds") await new Promise((done) => setTimeout(done, 700))
      return answers[method](params as never) as never
    },
    startNode: async () => {},
    openFile: async () => {},
    saveFile: async () => true,
    saveFolderFile: async () => true,
    openFolderFile: desktop ? async () => {} : null,
    showFolderFile: desktop ? async () => {} : null,
    pick: desktop
      ? async (kind, from) => (kind === "new" ? `/media/usb/${from}` : `/home/library/${kind}`)
      : null,
    keep: desktop ? null : async () => true,
    send: async ({ at, data }) => at + data.size,
    terminal: desktop ? null : { connect: sampleSocket },
    read: desktop ? null : async () => new Blob(["Trăm năm trong cõi người ta\n"]),
    system: desktop
      ? {
          startsAlong: async () => startsAlong,
          startAlong: async (on) => {
            startsAlong = on
          },
          notify: async () => {},
        }
      : null,
    watch: () => () => {},
  }
}
