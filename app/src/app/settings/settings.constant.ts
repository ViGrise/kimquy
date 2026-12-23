/** The groups of options, in the order of the configuration file. */
export const GROUPS = [
  "network",
  "storage",
  "updates",
  "licenses",
  "sharing",
  "serve",
  "web",
  "guest",
  "compute",
  "audits",
  "healing",
  "blocklist",
  "reputation",
  "search",
  "cache",
  "log",
  "ip_data",
  "bittorrent",
  "sources",
] as const

/** How long the settings file stays unchanged before the node checks it, in milliseconds. */
export const CHECK_DELAY = 400

/** Placeholders of a field, by the kind of its option. */
export const HINTS: Partial<Record<string, { placeholder: string; suffix?: boolean }>> = {
  address: { placeholder: "0.0.0.0:4433" },
  count: { placeholder: "0" },
  size: { placeholder: "10 GiB" },
  seconds: { placeholder: "600", suffix: true },
  file: { placeholder: "/full/path" },
  folder: { placeholder: "/full/path" },
  proxy: { placeholder: "socks5h://127.0.0.1:9050" },
}
