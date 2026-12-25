/**
 * The tabs of the options, each with the groups of the configuration file it
 * shows. `upkeep` comes last and takes the groups that no tab names.
 */
export const TABS = {
  storage: ["storage", "files", "updates", "licenses", "blocklist", "search", "cache"],
  network: ["network", "ip_data"],
  sharing: ["sharing", "serve"],
  sources: ["sources", "bittorrent"],
  web: ["web", "guest"],
  upkeep: ["releases", "alerts", "audits", "healing", "reputation", "compute", "log"],
} as const

export type OptionTab = keyof typeof TABS

/** Options that few people change, which a tab folds away below the others. */
export const ADVANCED: readonly string[] = [
  "storage.count_published",
  "cache.mount_size",
  "cache.read_ahead",
  "network.dht_per_range",
  "network.local_addresses",
  "network.transport",
  "network.bridges",
  "network.transport_command",
  "ip_data.country_file",
  "ip_data.network_file",
  "ip_data.city_file",
  "serve.work_bits",
  "serve.peer_requests",
  "serve.ban_time",
  "sources.order",
  "sources.reader_wait",
  "sources.reader_min_rate",
  "sources.http.local_addresses",
  "sources.http.fetch_for_readers",
  "sources.http.fetch_for_healing",
  "sources.http.rate",
  "sources.bittorrent.fetch_for_readers",
  "sources.bittorrent.fetch_for_healing",
  "sources.bittorrent.rate",
  "sources.iroh-blobs.fetch_for_readers",
  "sources.iroh-blobs.fetch_for_healing",
  "sources.iroh-blobs.rate",
  "bittorrent.bind",
  "bittorrent.peers",
  "bittorrent.seed_ratio",
  "bittorrent.seed_time",
  "web.files",
  "guest.downloads_at_once",
  "healing.transfers",
  "reputation.trusted",
  "compute.threads",
]

/** Placeholders of a field, by the kind of its option. */
export const HINTS: Partial<Record<string, { placeholder: string; suffix?: boolean }>> = {
  address: { placeholder: "0.0.0.0:4433" },
  count: { placeholder: "0" },
  size: { placeholder: "10 GiB" },
  seconds: { placeholder: "600", suffix: true },
  file: { placeholder: "/full/path" },
  folder: { placeholder: "/full/path" },
  proxy: { placeholder: "socks5h://127.0.0.1:9050" },
  url: { placeholder: "https://chat.example.org/hooks/kimquy" },
}
