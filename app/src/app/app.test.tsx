import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react"
import { geoEqualEarth } from "d3-geo"
import { readFileSync } from "node:fs"
import { afterEach, expect, test, vi } from "vitest"
import map from "@/assets/world-map.json"
import i18n, { AS_IS, speak } from "@/i18n"
import { LANGUAGE_NAMES, LOCALE, systemLanguage } from "@/i18n/constant"
import enUS from "@/i18n/locales/en-US.json"
import { SignedOut } from "@/services/common/client"
import type { Client } from "@/services/common/client.type"
import { sampleClient } from "@/services/common/sample"
import { sampleGuestClient } from "@/services/guest/guest.sample"
import type { MapNode, Overview, Status } from "@/services/node/node.type"
import { useAppearanceStore } from "@/stores/useAppearanceStore"
import { useDraftStore } from "@/stores/useDraftStore"
import { useLayoutStore } from "@/stores/useLayoutStore"
import { useNoticeStore } from "@/stores/useNoticeStore"
import { useTableStore } from "@/stores/useTableStore"
import { followAppearance } from "@/utils/appearance"
import { fileIcon } from "@/utils/fileType"
import { isPrivateWay } from "@/utils/files"
import { size } from "@/utils/format"
import { health } from "@/utils/health"
import { groupOf, readValue } from "@/utils/options"
import { compare } from "@/utils/sort"
import { App } from "."
import { GuestApp } from "./guest"
import { MOST_ZOOM, clustersOf, pointOf } from "./network/map"
import { ADVANCED, TABS } from "./settings/settings.constant"

type Asked = [method: string, params: unknown]

const TEXTS = import.meta.glob<Record<string, string>>("../i18n/locales/*.json", {
  eager: true,
  import: "default",
})

/**
 * Languages whose words stay the same for every number. The system's rules may
 * still tell numbers apart for them, which differs from one version to another.
 */
const ONE_FORM: string[] = [
  LOCALE.ID_ID,
  LOCALE.MS_MY,
  LOCALE.VI_VN,
  LOCALE.TH_TH,
  LOCALE.MY_MM,
  LOCALE.KM_KH,
  LOCALE.KO_KR,
  LOCALE.JA_JP,
  LOCALE.ZH_CN,
  LOCALE.ZH_TW,
]

/** The sample node, with what the pages asked of it. */
function recording(changes: Partial<Client> = {}): [Client, Asked[]] {
  const sample = sampleClient()
  const asked: Asked[] = []
  const client: Client = {
    ...sample,
    call: (method, params) => {
      asked.push([method, params])
      return sample.call(method, params)
    },
    ...changes,
  }
  return [client, asked]
}

const show = (client: Client, path = "/") => {
  window.history.replaceState(null, "", path)
  render(<App client={client} />)
}

const sent = (asked: Asked[], method: string) => asked.filter(([m]) => m === method).at(-1)?.[1]

/** Opens a choice and picks one of its options. */
function choose(box: HTMLElement, option: string) {
  fireEvent.click(box)
  fireEvent.click(screen.getByRole("option", { name: option, hidden: true }))
}

afterEach(() => {
  cleanup()
  useDraftStore.setState(useDraftStore.getInitialState())
  useTableStore.setState({ views: {} })
  useLayoutStore.setState(useLayoutStore.getInitialState())
  useNoticeStore.setState(useNoticeStore.getInitialState())
})

test("following a catalog sends its ID and the space chosen", async () => {
  const [client, asked] = recording()
  show(client, "/explore")
  fireEvent.click(await screen.findByRole("button", { name: "Follow by ID" }))
  const dialog = within(screen.getByRole("dialog"))
  const follow = dialog.getByRole("button", { name: "Follow" }) as HTMLButtonElement
  const field = dialog.getByLabelText("Catalog ID")
  fireEvent.change(field, { target: { value: "not an ID" } })
  expect(follow.disabled).toBe(true)
  // An ID pasted from a message brings spaces and capitals along.
  fireEvent.change(field, { target: { value: ` ${"AB".repeat(32)}\n` } })
  fireEvent.change(dialog.getByRole("slider"), { target: { value: "5" } })
  fireEvent.click(follow)
  await waitFor(() =>
    expect(sent(asked, "follow")).toEqual({ catalog: "ab".repeat(32), space: 20e9 }),
  )
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
})

test("a refused change says why and leaves the dialog open", async () => {
  const sample = sampleClient()
  const [client] = recording({
    call: (method, params) =>
      method === "follow"
        ? Promise.reject(new Error("the settings file cannot be written"))
        : sample.call(method, params),
  })
  show(client, "/explore")
  fireEvent.click((await screen.findAllByRole("button", { name: "Follow" }))[0] as HTMLElement)
  const dialog = within(screen.getByRole("dialog"))
  fireEvent.click(dialog.getByRole("button", { name: "Follow" }))
  expect((await dialog.findByRole("alert")).textContent).toContain("cannot be written")
})

test("a switch moves at once, and goes back when the node refuses the change", async () => {
  const sample = sampleClient()
  let answer: (refused: boolean) => void = () => {}
  const [client] = recording({
    call: (method, params) =>
      method === "setOptions"
        ? new Promise((resolve, reject) => {
            answer = (refused) =>
              refused
                ? reject(new Error("the node refused it"))
                : resolve(sample.call(method, params))
          })
        : sample.call(method, params),
  })
  show(client, "/transfers")
  fireEvent.click(await screen.findByRole("button", { name: "Sharing settings" }))
  const healing = await screen.findByRole("switch", { name: "Rebuild lost pieces" })
  expect(healing.getAttribute("aria-checked")).toBe("true")
  fireEvent.click(healing)
  await waitFor(() => expect(healing.getAttribute("aria-checked")).toBe("false"))
  expect(healing.getAttribute("aria-busy")).toBe("true")
  await act(async () => answer(true))
  await waitFor(() => expect(healing.getAttribute("aria-checked")).toBe("true"))
  expect((await screen.findByRole("alert")).textContent).toContain("refused")
})

test("what a person typed stays when the node refuses it", async () => {
  const sample = sampleClient()
  const [client] = recording({
    call: (method, params) =>
      method === "setOptions"
        ? Promise.reject(new Error("line 2 is no seed"))
        : sample.call(method, params),
  })
  show(client, "/settings")
  fireEvent.change(await screen.findByRole("searchbox"), { target: { value: "network.seeds" } })
  const seeds = (await screen.findByRole("textbox", { name: "network.seeds" })) as HTMLInputElement
  fireEvent.change(seeds, { target: { value: "seeds.example.org\nseed s" } })
  const row = within(seeds.parentElement?.parentElement as HTMLElement)
  fireEvent.click(row.getByRole("button", { name: "Save" }))
  expect((await screen.findByRole("alert")).textContent).toContain("line 2")
  expect(seeds.value).toBe("seeds.example.org\nseed s")
})

test("a node that stops answering is said to, over what it last showed", async () => {
  const sample = sampleClient()
  let gone = false
  let look = () => {}
  const [client] = recording({
    call: (method, params) =>
      gone ? Promise.reject(new Error("connection refused")) : sample.call(method, params),
    watch: (changed) => {
      look = changed
      return () => {}
    },
  })
  show(client, "/catalogs")
  await screen.findByRole("heading", { name: "Catalogs", level: 1 })
  gone = true
  act(() => look())
  const banner = await screen.findByText("The node does not answer", {}, { timeout: 8000 })
  expect(banner.parentElement?.textContent).toContain("connection refused")
  expect(screen.getByRole("heading", { name: "Catalogs", level: 1 })).toBeTruthy()
}, 10_000)

test("links change the address without loading the page again, and back returns", async () => {
  const [client, asked] = recording()
  show(client, "/catalogs")
  fireEvent.click(await screen.findByRole("link", { name: "Network" }))
  expect(await screen.findByRole("heading", { name: "Network", level: 1 })).toBeTruthy()
  expect(window.location.pathname).toBe("/network")
  expect(asked.filter(([method]) => method === "state")).toHaveLength(1)
  act(() => window.history.back())
  expect(await screen.findByRole("heading", { name: "Catalogs", level: 1 })).toBeTruthy()
})

test("only files that show something offer to open", async () => {
  const [client] = recording()
  show(client, `/catalog/${"05".repeat(32)}/files`)
  fireEvent.click(await screen.findByRole("button", { name: /^reels/ }))
  fireEvent.click(await screen.findByRole("button", { name: /^tools/ }))
  const row = async (name: RegExp) =>
    within((await screen.findByRole("rowheader", { name })).closest("tr") as HTMLElement)
  expect((await row(/reel 1\.mp4/)).getByRole("button", { name: "Open" })).toBeTruthy()
  expect((await row(/reel-viewer\.zip/)).queryByRole("button", { name: "Open" })).toBeNull()
})

const columnOf = (table: HTMLElement, name: string) => {
  const headers = within(table).getAllByRole("columnheader")
  const at = headers.findIndex((header) => header.textContent === name)
  return within(table)
    .getAllByRole("row")
    .slice(1)
    .map((row) => row.children[at]?.textContent)
}

test("a table sorts by the column clicked and remembers the columns shown", async () => {
  const [client] = recording()
  show(client, "/catalogs")
  const table = await screen.findByRole("table")
  fireEvent.click(within(table).getByRole("button", { name: "Held" }))
  // 7.6 GB stands before 12.9 GB: sizes sort as numbers and not as text.
  expect(columnOf(table, "Held").slice(0, 4)).toEqual(["0 B", "3.1 GB", "7.6 GB", "12.9 GB"])
  fireEvent.click(within(table).getByRole("button", { name: "Held" }))
  expect(columnOf(table, "Held")[0]).toBe("62.1 GB")
  fireEvent.click(within(table).getByRole("button", { name: "Choose columns" }))
  fireEvent.click(screen.getByRole("checkbox", { name: "Role" }))
  expect(within(table).queryByRole("button", { name: "Role" })).toBeNull()
  cleanup()
  show(client, "/catalogs")
  const again = await screen.findByRole("table")
  expect(within(again).queryByRole("button", { name: "Role" })).toBeNull()
  expect(columnOf(again, "Held")[0]).toBe("62.1 GB")
})

test("a third click on a header takes the sorting away, also where a table has one", async () => {
  const [client] = recording()
  show(client, "/catalogs")
  const table = await screen.findByRole("table")
  const first = () => within(table).getAllByRole("rowheader")[0]?.textContent
  const name = within(table).getByRole("button", { name: "Catalog" })
  fireEvent.click(name)
  expect(first()).toBe("Catalogs we recommend")
  fireEvent.click(name)
  expect(first()).toBe("World Documentary Archive")
  fireEvent.click(name)
  expect(first()).toMatch(/^Public Domain Library/)
  expect(name.closest("th")?.getAttribute("aria-sort")).toBeNull()
  cleanup()

  show(client, "/explore")
  const header = await screen.findByRole("columnheader", { name: "Catalog" })
  expect(header.getAttribute("aria-sort")).toBe("ascending")
  fireEvent.click(within(header).getByRole("button"))
  fireEvent.click(within(header).getByRole("button"))
  expect(header.getAttribute("aria-sort")).toBeNull()
})

test("a missing value sorts last in both directions", () => {
  const sorted = (down: boolean) => [null, 2, 10].sort((a, b) => compare(a, b, down))
  expect(sorted(false)).toEqual([2, 10, null])
  expect(sorted(true)).toEqual([10, 2, null])
})

test("a browser without a session is told how to get one", async () => {
  const [client] = recording({ call: () => Promise.reject(new SignedOut()) })
  show(client)
  expect(await screen.findByText("This browser has no access yet")).toBeTruthy()
})

test("health puts lost files before missing holders, and those before rebuilding", () => {
  const none = { count: 0, bytes: 0 }
  const status = (live: number, holders: number, belowTarget: number): Status => ({
    holders: Array.from({ length: holders }, () => ({
      publicKey: "",
      thisNode: false,
      space: 1,
      country: null,
      network: null,
      standing: "proven",
      answered: true,
      provenSince: 0,
      declaredCountry: null,
      route: null,
    })),
    files: 1,
    checked: 1,
    piecesPerGroup: 40,
    belowTarget,
    needsSource: 0,
    spread: { enough: none, below: none, critical: none, lost: none, unknown: none },
    weakest: { content: "", path: "", live, target: 36, needed: 10 },
    listed: [],
  })
  expect(health(status(9, 9, 1)).state).toBe("atRisk")
  expect(health(status(21, 21, 1))).toMatchObject({ state: "needsHolders", missing: 19 })
  expect(health(status(34, 44, 1)).state).toBe("rebuilding")
  expect(health(status(38, 44, 0)).state).toBe("healthy")
})

test("a catalog page tells how far a large catalog was checked", async () => {
  const [client] = recording()
  show(client, `/catalog/${"01".repeat(32)}`)
  expect(await screen.findByText(/14,978 of 124,820 files checked so far/)).toBeTruthy()
})

test("a holder behind a relay shows the relay in place of an address", async () => {
  const [client] = recording()
  show(client, `/catalog/${"05".repeat(32)}/holders`)
  const table = await screen.findByRole("table", { name: "Holders" })
  expect(within(table).getByText("198.51.100.11")).toBeTruthy()
  const relayed = within(table).getAllByText("relay.example.org")[0]?.closest("tr") as HTMLElement
  expect(within(relayed).getByText("Relay")).toBeTruthy()
  expect(within(relayed).getByText("(declared)")).toBeTruthy()
})

test("transfers fold by catalog, and a file chosen shows who it comes from", async () => {
  const [client, asked] = recording()
  show(client, "/transfers")
  const table = await screen.findByRole("table", { name: "Transfers" })
  const group = within(table).getByRole("button", { name: /Scientific Image Collection/ })
  expect(group.textContent).toContain("2")
  fireEvent.click(group.closest("tr") as HTMLElement)
  expect(within(table).queryByText("plates/Orchids of Annam.tar")).toBeNull()
  expect(window.location.pathname).toBe("/transfers")
  fireEvent.click(group)
  fireEvent.click(within(table).getByText("plates/Orchids of Annam.tar"))
  const peers = await screen.findByRole("table", { name: "Peers" })
  expect(within(peers).getByText("198.51.100.20")).toBeTruthy()
  expect(within(peers).getAllByText("Relay").length).toBeGreaterThan(0)
  expect(sent(asked, "fileTransfer")).toEqual({ content: "2a".repeat(32), flow: "holding" })
  // A file of 2.2 TB still shows as 80 squares.
  fireEvent.click(screen.getByRole("tab", { name: "Pieces" }))
  expect(await screen.findByText(/Each square is 328 groups/)).toBeTruthy()
  fireEvent.click(screen.getByRole("tab", { name: "Pieces" }))
  expect(screen.queryByRole("tabpanel")).toBeNull()
})

test("a node on the map opens its details, which lead to its transfers alone", async () => {
  const [client, asked] = recording()
  show(client, "/network")
  // A country with many nodes shows their number; a node alone, its address.
  fireEvent.click(await screen.findByRole("button", { name: "203.0.113.20, Vietnam" }))
  const dialog = within(await screen.findByRole("dialog", { name: "203.0.113.20, Vietnam" }))
  expect(await dialog.findByText("sound/Voices of the delta.flac")).toBeTruthy()
  expect(window.location.pathname).toBe("/network")
  fireEvent.click(dialog.getByRole("link", { name: "See transfers" }))
  const table = await screen.findByRole("table", { name: "Transfers" })
  expect(sent(asked, "fileTransfers")).toEqual({ with: "203.0.113.20" })
  expect(within(table).getByText("sound/Voices of the delta.flac")).toBeTruthy()
  expect(within(table).queryByText("plates/Orchids of Annam.tar")).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "Show all" }))
  expect(await screen.findByText("plates/Orchids of Annam.tar")).toBeTruthy()
})

test("peers behind a relay are counted at the relay, without places of their own", async () => {
  const [client] = recording()
  show(client, "/network")
  const relay = await screen.findByRole("button", { name: "relay.example.org, Singapore" })
  expect(relay.textContent).toBe("3")
  fireEvent.focus(relay)
  expect(await screen.findByText(/A relay with 3 peers behind it/)).toBeTruthy()
})

test("joining tells whether the node of the invite answered, and lists it", async () => {
  const [client, asked] = recording()
  show(client, "/network/invites")
  const field = await screen.findByLabelText("Invite of another node")
  const join = async (invite: string) => {
    fireEvent.change(field, { target: { value: invite } })
    const button = screen.getByRole("button", { name: "Join" }) as HTMLButtonElement
    await waitFor(() => expect(button.disabled).toBe(false))
    fireEvent.click(button)
  }
  const slow = { timeout: 3000 }
  await join("kimquy1:bmV3")
  expect(await screen.findByText("Joined. That node answered.", {}, slow)).toBeTruthy()
  await join("kimquy1:b2xk-away")
  expect(await screen.findByText("That node did not answer", {}, slow)).toBeTruthy()

  // Removing one keeps the others, and waits until the person confirms it.
  const removes = () => screen.getAllByRole("button", { name: "Remove" })
  await waitFor(() => expect(removes()).toHaveLength(4))
  const changes = () => asked.filter(([method]) => method === "setOptions").length
  const before = changes()
  fireEvent.click(removes()[1] as HTMLElement)
  const dialog = within(screen.getByRole("dialog", { name: "Remove 198.51.100.81?" }))
  expect(changes()).toBe(before)
  fireEvent.click(dialog.getByRole("button", { name: "Remove the invite" }))
  await waitFor(() =>
    expect(sent(asked, "setOptions")).toEqual({
      options: { "network.seeds": ["kimquy1:bGlicmFyeQ", "kimquy1:bmV3", "kimquy1:b2xk-away"] },
    }),
  )
  await waitFor(() => expect(removes()).toHaveLength(3), slow)
})

test("contacts behind a relay are listed, though no map shows them", async () => {
  const [client] = recording()
  show(client, "/network")
  fireEvent.click(await screen.findByRole("link", { name: /^Contacts/ }))
  const table = await screen.findByRole("table", { name: "Contacts" })
  expect(window.location.pathname).toBe("/network/contacts")
  expect(within(table).getAllByText("relay.example.org").length).toBeGreaterThan(0)
  expect(screen.getByRole("link", { name: "Network" }).getAttribute("aria-current")).toBe("page")
})

test("a node is shown by the name it gives itself, never without its key", async () => {
  const [client, asked] = recording()
  show(client, "/network/contacts")
  const name = await screen.findByText("Amsterdam City Library")
  expect(within(name.closest("tr") as HTMLElement).getByText("676767676767")).toBeTruthy()

  cleanup()
  show(client, "/settings")
  const field = await screen.findByLabelText("Name of this node")
  const save = screen.getByRole("button", { name: "Save" }) as HTMLButtonElement
  fireEvent.change(field, { target: { value: " My node " } })
  await waitFor(() => expect(save.disabled).toBe(false))
  fireEvent.click(save)
  await waitFor(() =>
    expect(sent(asked, "setOptions")).toEqual({ options: { "network.name": "My node" } }),
  )
  await waitFor(() => expect((field as HTMLInputElement).value).toBe("My node"))
  // An empty name takes the name away.
  fireEvent.change(field, { target: { value: "" } })
  fireEvent.click(save)
  await waitFor(() =>
    expect(sent(asked, "setOptions")).toEqual({ options: { "network.name": null } }),
  )
})

test("the language and the theme change at once and are remembered", async () => {
  const stop = followAppearance()
  const [client] = recording()
  show(client, "/settings")
  fireEvent.click(await screen.findByRole("button", { name: "Dark" }))
  expect(document.documentElement.dataset.theme).toBe("dark")
  choose(screen.getByRole("combobox", { name: /^Language/ }), "Tiếng Việt")
  expect(await screen.findByRole("heading", { name: "Cài đặt", level: 1 })).toBeTruthy()
  expect(document.documentElement.lang).toBe("vi-VN")
  expect(size(1.9e9)).toBe("1,9 GB")
  expect(JSON.parse(localStorage.getItem("kimquy-appearance") ?? "{}").state).toEqual({
    theme: "dark",
    language: "vi-VN",
  })
  act(() => useAppearanceStore.setState(useAppearanceStore.getInitialState()))
  expect(await screen.findByRole("heading", { name: "Settings", level: 1 })).toBeTruthy()
  stop()
})

test("every language has every text, with its plural forms and the same values", () => {
  const values = (text = "") =>
    [...text.matchAll(/\{\{\s*(\w+)|<(\/?\w+)>/g)].map((found) => found[1] ?? found[2]).sort()
  const english = enUS as Record<string, string>
  for (const locale of Object.values(LOCALE)) {
    const texts = TEXTS[`../i18n/locales/${locale}.json`] ?? {}
    const rules = new Intl.PluralRules(locale)
    const forms = ONE_FORM.includes(locale) ? ["other"] : rules.resolvedOptions().pluralCategories
    const wanted = Object.keys(english).flatMap((key) => {
      if (key.endsWith("_one")) return []
      const base = key.replace(/_other$/, "")
      return `${base}_one` in english ? forms.map((form) => [`${base}_${form}`, key]) : [[key, key]]
    })
    expect(Object.keys(texts).sort(), locale).toEqual(wanted.map(([key]) => key).sort())
    // A form for one number alone, such as the Arabic dual, may leave the number out.
    const taken = Array.from({ length: 200 }, (_, n) => rules.select(n))
    const alone = forms.filter((form) => taken.filter((one) => one === form).length === 1)
    for (const [key = "", source = ""] of wanted) {
      const found = values(texts[key])
      const expected = values(english[source])
      const left = alone.some((form) => key.endsWith(`_${form}`)) && !found.includes("count")
      expect([locale, key, found]).toEqual([
        locale,
        key,
        left ? expected.filter((value) => value !== "count") : expected,
      ])
    }
  }
})

test("a choice is made with the keys, and Escape leaves it as it was", async () => {
  const [client] = recording()
  show(client, "/settings")
  const box = await screen.findByRole("combobox", { name: /^Language/ })
  const picked = () => useAppearanceStore.getState().language
  const options = () => screen.queryAllByRole("option", { hidden: true })
  fireEvent.keyDown(box, { key: "ArrowDown" })
  expect(options().map((one) => one.textContent)).toEqual([
    "System",
    ...Object.values(LANGUAGE_NAMES),
  ])
  fireEvent.keyDown(box, { key: "End" })
  fireEvent.keyDown(box, { key: "Escape" })
  expect(options()).toHaveLength(0)
  expect(picked()).toBe("system")
  // Letters go to the option that begins with them.
  fireEvent.keyDown(box, { key: "t" })
  fireEvent.keyDown(box, { key: "Enter" })
  expect(picked()).toBe("vi-VN")
  act(() => useAppearanceStore.setState(useAppearanceStore.getInitialState()))
})

test("a number whose form a language lacks is told in that language", async () => {
  const select = vi.spyOn(Intl.PluralRules.prototype, "select").mockReturnValue("one")
  await speak(LOCALE.VI_VN)
  expect(i18n.t("common.ago.days", { count: 1 })).toBe("1 ngày trước")
  select.mockRestore()
  await speak(LOCALE.EN_US)
})

test("the first language of the system that the app speaks is used", () => {
  expect(systemLanguage(["zu-ZA", "vi", "en-US"])).toBe("vi-VN")
  expect(systemLanguage(["en-GB"])).toBe("en-US")
  expect(systemLanguage(["zh-HK"])).toBe("zh-TW")
  expect(systemLanguage(["zh-SG"])).toBe("zh-CN")
  expect(systemLanguage(["ar-EG"])).toBe("ar")
  expect(systemLanguage(["sw-KE"])).toBe("sw-TZ")
  expect(systemLanguage(["pt"])).toBe("pt-BR")
  expect(systemLanguage(["pt-PT"])).toBe("pt-PT")
  expect(systemLanguage(["zu-ZA"])).toBe("en-US")
})

test("a page read from right to left keeps names and sizes in their own order", async () => {
  await speak(LOCALE.HE_IL)
  expect(document.documentElement.dir).toBe("rtl")
  expect(i18n.t("common.follow.titleNamed", { name: "Maps" })).toContain("\u2068Maps\u2069")
  expect(i18n.t("catalog.recover.nextName", { name: "Maps", ...AS_IS })).toMatch(/^Maps /)
  expect(size(1.9e9)).toBe("\u20661.9 GB\u2069")
  await speak(LOCALE.EN_US)
  expect(document.documentElement.dir).toBe("ltr")
})

test("the map draws a longitude and a latitude where the drawn countries are", () => {
  const projection = geoEqualEarth()
    .scale(map.scale)
    .translate(map.translate as [number, number])
  for (const [longitude, latitude] of [
    [106.63, 10.82],
    [-121.89, 37.34],
    [-46.63, -23.55],
    [25.7, 71.1],
  ] as const) {
    const [x = 0, y = 0] = projection([longitude, latitude]) ?? []
    const drawn = pointOf({ city: null, longitude, latitude })
    expect(drawn.x).toBeCloseTo(x, 3)
    expect(drawn.y).toBeCloseTo(y, 3)
  }
})

test("places by city are asked of the node and told as a guess", async () => {
  const [client, asked] = recording()
  show(client, "/network")
  const cities = (await screen.findByRole("switch", {
    name: "Places by city",
  })) as HTMLButtonElement
  await waitFor(() => expect(cities.disabled).toBe(false))
  fireEvent.click(cities)
  await waitFor(() =>
    expect(sent(asked, "setOptions")).toEqual({ options: { "ip_data.city": true } }),
  )
  expect(await screen.findByRole("button", { name: /, near São Paulo, Brazil/ })).toBeTruthy()
})

test("the zoom button enlarges the map around this node", async () => {
  const [client] = recording()
  show(client, "/network")
  await screen.findByRole("button", { name: "203.0.113.20, Vietnam" })
  const shown = screen.getByRole("group", { name: "Live" })
  const button = screen.getByRole("button", { name: "Zoom in" })
  for (let i = 0; i < 3; i++) fireEvent.click(button)
  const [homeX = 0, homeY = 0] = map.centers.VN
  await waitFor(() => {
    const [x = 0, y = 0, width = 0, height = 0] = (shown.getAttribute("viewBox") ?? "")
      .split(" ")
      .map(Number)
    // Clicks in a row add up, also while the map still moves.
    expect(width).toBeCloseTo(map.width / 1.8 ** 3, 3)
    // Its neighbors on the map may push it a little.
    expect(Math.abs(x + width / 2 - homeX)).toBeLessThan(12)
    expect(Math.abs(y + height / 2 - homeY)).toBeLessThan(12)
  })
})

test("cities next to each other are one mark until the map is enlarged", () => {
  const at = (id: string, latitude: number, longitude: number): MapNode => ({
    id,
    route: null,
    country: "DE",
    place: { city: id, latitude, longitude },
    contact: true,
    files: 0,
    down: 0,
    up: 0,
  })
  const nodes = [at("Bonn", 50.73, 7.1), at("Cologne", 50.94, 6.96)]
  const nowhere = { country: null, place: null }
  expect(clustersOf(nodes, nowhere)).toHaveLength(1)
  expect(clustersOf(nodes, nowhere, [], 1 / MOST_ZOOM)).toHaveLength(2)
})

test("nodes of neighboring countries do not cover each other on the map", () => {
  const node = (country: string, i: number): MapNode => ({
    id: `${country}${i}`,
    route: null,
    country,
    place: null,
    contact: true,
    files: 0,
    down: 0,
    up: 0,
  })
  const nodes = ["DE", "NL", "BE", "LU", "FR", "CH"].flatMap((country, n) =>
    Array.from({ length: 3 * n + 1 }, (_, i) => node(country, i)),
  )
  const clusters = clustersOf(nodes, { country: "DE", place: null })
  expect(clusters).toHaveLength(6)
  clusters.forEach((a, i) => {
    for (const b of clusters.slice(i + 1)) {
      expect(Math.hypot(a.x - b.x, a.y - b.y)).toBeGreaterThan(a.radius + b.radius - 1)
    }
  })
})

test("a setting keeps the kind of its value", () => {
  expect(readValue("20", "count")).toBe(20)
  expect(readValue("5 GiB", "size")).toBe("5 GiB")
  expect(readValue("ice=a,b\n\n c ", "list")).toEqual(["ice=a,b", "c"])
  expect(readValue("a\nb\n", "list")).toEqual(["a", "b"])
  expect(readValue("", "list")).toEqual([])
  expect(readValue("false", "flag")).toBe(false)
  expect(readValue(" ", "word")).toBeNull()
})

test("the icon of a file follows the ending of its name", () => {
  expect(fileIcon("reels/Harbour.MP4")).toBe("video")
  expect(fileIcon("data/stations.tar.gz")).toBe("archive")
  expect(fileIcon("maps.pdf/README")).toBe("file")
  expect(fileIcon("home/.zip")).toBe("file")
})

test("a guest looks through a catalog and downloads only what is offered", async () => {
  const sample = sampleGuestClient()
  window.history.replaceState(null, "", "/")
  render(<GuestApp client={{ ...sample, showsNode: false }} />)
  expect(await screen.findByText("City Library")).toBeTruthy()
  fireEvent.click(await screen.findByRole("link", { name: "World Documentary Archive" }))
  fireEvent.click(await screen.findByRole("button", { name: /^reels/ }))
  const row = async (name: RegExp) =>
    within((await screen.findByRole("rowheader", { name })).closest("tr") as HTMLElement)
  // The credit that the license asks for stands beside the file.
  expect((await row(/reel 1/)).getByText("CC-BY-4.0 · Harbour Museum")).toBeTruthy()
  expect((await row(/reel 1/)).getByRole("link", { name: "Download" })).toBeTruthy()
  expect((await row(/reel 2/)).queryByRole("link", { name: "Download" })).toBeNull()
  expect(screen.queryByRole("navigation")).toBeNull()
})

test("a guest is told that the health of a catalog is still being asked", async () => {
  const sample = sampleGuestClient()
  const client: typeof sample = {
    ...sample,
    call: async (method, params) =>
      method === "health" ? (null as never) : sample.call(method, params),
  }
  window.history.replaceState(null, "", `/catalog/${"05".repeat(32)}`)
  render(<GuestApp client={client} />)
  const panel = (await screen.findByRole("heading", { name: "File health" })).closest("section")
  expect(within(panel as HTMLElement).getByText("Asking its holders")).toBeTruthy()
})

test("a guest sees the node by numbers alone, and chooses the theme", async () => {
  const stop = followAppearance()
  window.history.replaceState(null, "", "/")
  render(<GuestApp client={sampleGuestClient()} />)
  expect(await screen.findByText("Join the network through this node")).toBeTruthy()
  expect(screen.getByRole("img", { name: "Network map" }).textContent).toContain(
    "Germany, 12 nodes",
  )
  const theme = () => screen.getByRole("button", { name: /^Theme/ })
  fireEvent.click(theme())
  fireEvent.click(theme())
  expect(theme().getAttribute("aria-label")).toBe("Theme: Dark")
  expect(document.documentElement.dataset.theme).toBe("dark")
  act(() => useAppearanceStore.setState(useAppearanceStore.getInitialState()))
  stop()
  cleanup()

  window.history.replaceState(null, "", "/")
  render(<GuestApp client={{ ...sampleGuestClient(), showsNode: false }} />)
  expect(await screen.findByRole("heading", { name: "Catalogs", level: 1 })).toBeTruthy()
  expect(screen.queryByRole("navigation")).toBeNull()
})

test("a catalog is shown to guests by a switch, which asks for their page", async () => {
  const [client, asked] = recording()
  show(client, `/catalog/${OWN}`)
  fireEvent.click(await screen.findByRole("switch", { name: "Show this catalog to guests" }))
  await waitFor(() =>
    expect(sent(asked, "setOptions")).toEqual({ catalog: OWN, options: { "guest.show": true } }),
  )
  expect(await screen.findByText(/Set guest\.listen/)).toBeTruthy()
  choose(screen.getByRole("combobox", { name: /^Files guests may download/ }), "View only")
  await waitFor(() =>
    expect(sent(asked, "setOptions")).toEqual({
      catalog: OWN,
      options: { "guest.downloads": "none" },
    }),
  )
})

test("sizes move to the next unit instead of showing 1,000", () => {
  expect([999, 999_700, 128.4e9, 4.8e12].map(size)).toEqual(["999 B", "1 MB", "128 GB", "4.8 TB"])
})

test("a catalog is checked again when its files change", async () => {
  const sample = sampleClient()
  let changed = () => {}
  let entries = 0
  let checks = 0
  const [client] = recording({
    watch: (call) => {
      changed = call
      return () => {}
    },
    call: async (method, params) => {
      const answer = await sample.call(method, params)
      if (method === "status") checks += 1
      if (method !== "overview") return answer
      const overview = answer as Overview
      const [first] = overview.catalogs
      return { ...overview, catalogs: [{ ...first, entries }] } as never
    },
  })
  show(client)
  await waitFor(() => expect(checks).toBe(1))
  entries = 1
  act(() => changed())
  await waitFor(() => expect(checks).toBe(2))
})

const OWN = "06".repeat(32)
const DIRECTORY = "07".repeat(32)

test("an owner adds a publisher by the key of its computer", async () => {
  const [client, asked] = recording()
  show(client, `/catalog/${OWN}/about`)
  fireEvent.click(await screen.findByRole("button", { name: "Add a publisher" }))
  const dialog = within(screen.getByRole("dialog"))
  const add = dialog.getByRole("button", { name: "Add" }) as HTMLButtonElement
  fireEvent.change(dialog.getByLabelText("Whose it is"), { target: { value: "Laptop" } })
  expect(add.disabled).toBe(true)
  fireEvent.change(dialog.getByLabelText("Key of the other computer"), {
    target: { value: ` ${"CD".repeat(32)} ` },
  })
  fireEvent.click(add)
  await waitFor(() =>
    expect(sent(asked, "addSigner")).toEqual({
      catalog: OWN,
      key: "cd".repeat(32),
      label: "Laptop",
    }),
  )
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
})

test("files are shown in folders, which open, or as one list", async () => {
  const [client, asked] = recording()
  show(client, `/catalog/${OWN}/files`)
  const sound = await screen.findByRole("button", { name: /^sound/ })
  expect(screen.getByRole("rowheader", { name: "Transcripts, 1962 to 1988.pdf" })).toBeTruthy()
  expect(sent(asked, "catalogFolder")).toEqual({ catalog: OWN, path: "", skip: 0 })
  fireEvent.click(sound)
  fireEvent.click(await screen.findByRole("button", { name: /^1962/ }))
  expect(await screen.findByRole("rowheader", { name: "Voices of the delta.flac" })).toBeTruthy()
  expect(sent(asked, "catalogFolder")).toEqual({ catalog: OWN, path: "sound/1962", skip: 0 })
  fireEvent.click(sound)
  expect(screen.queryByRole("rowheader", { name: "Voices of the delta.flac" })).toBeNull()
  expect(sent(asked, "files")).toBeUndefined()

  fireEvent.click(screen.getByRole("button", { name: "List" }))
  const whole = "sound/1962/Voices of the delta.flac"
  expect(await screen.findByRole("rowheader", { name: whole })).toBeTruthy()
  expect(screen.queryByRole("button", { name: /^sound/ })).toBeNull()
})

test("a file leaves a catalog only after its publisher says why", async () => {
  const [client, asked] = recording()
  show(client, `/catalog/${OWN}/files`)
  const files = await screen.findByRole("table", { name: "Files" })
  fireEvent.click(await within(files).findByRole("button", { name: /^reels/ }))
  const reel = await within(files).findByRole("rowheader", { name: /reel 1/ })
  const row = within(reel.closest("tr") as HTMLElement)
  fireEvent.click(row.getByRole("button", { name: "Remove" }))
  expect(sent(asked, "unpublishFile")).toBeUndefined()
  const dialog = within(screen.getByRole("dialog"))
  choose(dialog.getByRole("combobox", { name: /^Reason/ }), "Copyright complaint")
  fireEvent.click(dialog.getByRole("button", { name: "Remove the file" }))
  await waitFor(() =>
    expect(sent(asked, "unpublishFile")).toEqual({
      catalog: OWN,
      content: "0a".repeat(32),
      reason: "copyright",
    }),
  )
})

test("a follower cannot change a catalog, and may ask to publish in it", async () => {
  const [client, asked] = recording()
  show(client, `/catalog/${"01".repeat(32)}/about`)
  const ask = await screen.findByRole("button", { name: "Ask to publish in it" })
  expect(screen.queryByRole("button", { name: "Edit" })).toBeNull()
  expect(screen.queryByRole("button", { name: "Remove" })).toBeNull()
  fireEvent.click(ask)
  expect(await screen.findByText("3e".repeat(32))).toBeTruthy()
  expect(sent(asked, "signerKey")).toEqual({ catalog: "01".repeat(32) })
})

test("new files of a locked catalog are approved as the page showed them", async () => {
  const [client, asked] = recording()
  show(client, `/catalog/${"01".repeat(32)}`)
  const row = (await screen.findByText("new/atlas.pdf")).closest("tr") as HTMLElement
  expect(within(row).getByText("New version of maps/atlas.pdf")).toBeTruthy()
  fireEvent.click(within(row).getByRole("button", { name: "Approve" }))
  await waitFor(() =>
    expect(sent(asked, "approve")).toEqual({
      catalog: "01".repeat(32),
      version: "46".repeat(32),
      files: ["47".repeat(32)],
    }),
  )
  fireEvent.click(await screen.findByRole("button", { name: "Approve all 2 files" }))
  await waitFor(() =>
    expect(sent(asked, "approve")).toEqual({
      catalog: "01".repeat(32),
      version: "46".repeat(32),
    }),
  )
})

test("a catalog goes to a new owner only with its request, its key and the recovery key", async () => {
  const [client, asked] = recording({ desktop: false })
  show(client, `/catalog/${OWN}/about`)
  fireEvent.click(await screen.findByRole("button", { name: "Hand it over" }))
  const dialog = within(screen.getByRole("dialog"))
  const submit = dialog.getByRole("button", { name: "Hand it over" }) as HTMLButtonElement
  fireEvent.change(dialog.getByLabelText("Request of the new owner"), {
    target: { value: "/tmp/owner.request" },
  })
  expect(submit.disabled).toBe(true)
  fireEvent.change(dialog.getByLabelText("Key the new owner told you"), {
    target: { value: "ab".repeat(32) },
  })
  expect(submit.disabled).toBe(true)
  fireEvent.change(dialog.getByLabelText("Recovery key"), {
    target: { value: "/media/usb/recovery.key" },
  })
  fireEvent.click(submit)
  await waitFor(() =>
    expect(sent(asked, "transferOwner")).toEqual({
      catalog: OWN,
      request: "/tmp/owner.request",
      key: "ab".repeat(32),
      recovery: "/media/usb/recovery.key",
    }),
  )
})

test("asking to own a catalog shows the key its owner compares", async () => {
  const [client, asked] = recording({ desktop: false, pick: null })
  show(client, `/catalog/${"01".repeat(32)}/about`)
  fireEvent.click(await screen.findByRole("button", { name: "Ask to own it" }))
  const dialog = within(screen.getByRole("dialog"))
  fireEvent.change(dialog.getByLabelText("Where to write the request"), {
    target: { value: "/tmp/owner.request" },
  })
  fireEvent.change(dialog.getByLabelText("Where to write the next recovery key"), {
    target: { value: "/tmp/next.key" },
  })
  fireEvent.click(dialog.getByRole("button", { name: "Write the request" }))
  expect(await screen.findByText("3f".repeat(32))).toBeTruthy()
  expect(sent(asked, "requestOwner")).toEqual({
    catalog: "01".repeat(32),
    out: "/tmp/owner.request",
    recoveryOut: "/tmp/next.key",
  })
})

test("a directory lists a catalog by its ID", async () => {
  const [client, asked] = recording()
  show(client, `/catalog/${DIRECTORY}`)
  const tabs = within(await screen.findByRole("navigation", { name: "Catalogs we recommend" }))
  expect(tabs.queryByRole("link", { name: /^Holders/ })).toBeNull()
  fireEvent.click(await screen.findByRole("button", { name: "List a catalog" }))
  const dialog = within(screen.getByRole("dialog"))
  fireEvent.change(dialog.getByLabelText("Catalog ID"), { target: { value: "ef".repeat(32) } })
  fireEvent.click(dialog.getByRole("button", { name: "List it" }))
  await waitFor(() =>
    expect(sent(asked, "listCatalog")).toMatchObject({
      directory: DIRECTORY,
      catalog: "ef".repeat(32),
    }),
  )
})

test("a browser picks the place of a new file in the folders of the node's machine", async () => {
  const [client, asked] = recording({ desktop: false, pick: null })
  show(client, "/publishing")
  fireEvent.click(await screen.findByRole("button", { name: "Create a catalog" }))
  fireEvent.change(screen.getByLabelText("Name"), { target: { value: "Delta" } })
  fireEvent.change(screen.getByLabelText("Contact for complaints"), {
    target: { value: "a@example.org" },
  })
  fireEvent.click(screen.getByRole("button", { name: "Browse", hidden: true }))
  fireEvent.click(await screen.findByRole("button", { name: "Folder above", hidden: true }))
  await waitFor(() => expect(sent(asked, "browse")).toEqual({ path: "/home" }))
  fireEvent.click(await screen.findByRole("button", { name: "library", hidden: true }))
  await screen.findByRole("button", { name: "publish", hidden: true })
  const pick = screen.getByRole("button", { name: "Choose", hidden: true }) as HTMLButtonElement
  const name = screen.getByLabelText("File name")
  // The node writes no key over a file that is there.
  fireEvent.change(name, { target: { value: "recovery.key" } })
  expect(pick.disabled).toBe(true)
  fireEvent.change(name, { target: { value: "delta.key" } })
  fireEvent.click(pick)
  fireEvent.click(screen.getByRole("button", { name: "Create", hidden: true }))
  await waitFor(() =>
    expect(sent(asked, "createCatalog")).toMatchObject({
      recoveryOut: "/home/library/delta.key",
    }),
  )
})

test("a recovery key without a backup is reminded of until a copy is checked", async () => {
  const [client, asked] = recording()
  show(client)
  fireEvent.click(await screen.findByRole("link", { name: "Check the backups" }))
  expect(window.location.pathname).toBe("/settings/keys")
  fireEvent.click(await screen.findByRole("button", { name: "Check a copy" }))
  fireEvent.change(screen.getByLabelText("Recovery key"), { target: { value: "/media/usb/k" } })
  fireEvent.click(screen.getByRole("button", { name: "Check", hidden: true }))
  await waitFor(() =>
    expect(sent(asked, "checkRecoveryKey")).toEqual({
      catalog: "06".repeat(32),
      recovery: "/media/usb/k",
    }),
  )
})

test("the overview says so when nothing needs attention, and not beside a reminder", async () => {
  const none = "Nothing needs your attention right now."
  const [sample] = recording()
  const answers: Partial<Record<string, unknown>> = {
    status: { ...(await sample.call("status", { catalog: "01".repeat(32) })), files: 0 },
  }
  const client = (): Client => ({
    ...sample,
    call: async (method, params) =>
      (answers[method] ?? (await sample.call(method, params))) as never,
  })
  show(client())
  await screen.findByRole("link", { name: "Check the backups" })
  expect(screen.queryByText(none)).toBeNull()

  cleanup()
  answers.keys = { nodeKey: "/node.key", catalogs: [] }
  answers.folders = []
  show(client())
  expect(await screen.findByText(none)).toBeTruthy()
})

test("every group of options has a tab and a name, and every fold holds options that exist", () => {
  const example = readFileSync("../config/kimquy.toml", "utf8")
  const names: string[] = []
  let table = ""
  for (const line of example.split("\n")) {
    table = line.match(/^#?\[([^[\]]+)\]$/)?.[1] ?? table
    const option = line.match(/^#?([a-z_]+) = /)?.[1]
    if (option && !line.startsWith("#[")) names.push(`${table}.${option}`)
  }
  const groups = new Set(names.map(groupOf).filter((group) => /^[a-z_]+$/.test(group)))
  groups.delete("path")
  const named: string[] = Object.values(TABS).flat()
  expect([...groups].filter((group) => !named.includes(group))).toEqual([])
  const texts = enUS as Record<string, string>
  expect(named.filter((group) => !texts[`settings.groups.${group}`])).toEqual([])
  expect(ADVANCED.filter((name) => !names.includes(name))).toEqual([])
})

test("a value is checked while it is typed, before it can be saved", async () => {
  const [client, asked] = recording()
  show(client, "/settings/guest")
  expect(
    (await screen.findByRole("tab", { name: "Web and guests" })).getAttribute("aria-selected"),
  ).toBe("true")
  fireEvent.click(await screen.findByText(/^Advanced/))
  const field = await screen.findByLabelText("guest.downloads_at_once")
  fireEvent.change(field, { target: { value: "many" } })
  expect(await screen.findByText(/must be a whole number/)).toBeTruthy()
  expect(field.getAttribute("aria-invalid")).toBe("true")
  const save = screen.getByRole("button", { name: "Save" }) as HTMLButtonElement
  expect(save.disabled).toBe(true)
  fireEvent.change(field, { target: { value: "4" } })
  await waitFor(() => expect(save.disabled).toBe(false))
  expect(sent(asked, "setOptions")).toBeUndefined()
})

test("what is typed in the settings outlives a reload, and is asked about before it is left", async () => {
  const [client, asked] = recording()
  const path = () => window.location.pathname
  show(client, "/settings/file")
  const file = () => screen.findByRole("textbox") as Promise<HTMLTextAreaElement>
  fireEvent.change(await file(), { target: { value: "[log]\nkeep = 30\n" } })
  const leaving = new Event("beforeunload", { cancelable: true })
  window.dispatchEvent(leaving)
  expect(leaving.defaultPrevented).toBe(true)

  // The page loads again at the same address, with what was typed.
  cleanup()
  await act(() => useDraftStore.persist.rehydrate())
  show(client, path())
  expect((await file()).value).toBe("[log]\nkeep = 30\n")

  fireEvent.click(screen.getByRole("button", { name: "Options" }))
  fireEvent.click(await screen.findByRole("button", { name: "Keep editing", hidden: true }))
  expect(path()).toBe("/settings/file")
  expect((await file()).value).toBe("[log]\nkeep = 30\n")
  fireEvent.click(screen.getByRole("link", { name: "Network" }))
  fireEvent.click(await screen.findByRole("button", { name: "Discard and leave", hidden: true }))
  await waitFor(() => expect(path()).toBe("/network"))
  expect(sent(asked, "writeConfig")).toBeUndefined()

  // With nothing typed nothing is asked.
  fireEvent.click(screen.getByRole("link", { name: "Settings" }))
  await waitFor(() => expect(path()).toBe("/settings"))
})

test("a section of options folds, stays so, and opens for an address that names it", async () => {
  const [client] = recording()
  show(client, "/settings/web")
  const section = () => screen.findByRole("button", { name: /^Guests/ })
  fireEvent.click(await section())
  expect((await section()).getAttribute("aria-expanded")).toBe("false")
  expect(screen.queryByLabelText("guest.show")).toBeNull()

  cleanup()
  show(client, "/settings/web")
  expect((await section()).getAttribute("aria-expanded")).toBe("false")
  cleanup()
  show(client, "/settings/guest")
  await waitFor(async () => expect((await section()).getAttribute("aria-expanded")).toBe("true"))
})

test("a catalog of this node publishes files, and shows the folders that do", async () => {
  // A browser names files on the node's machine too.
  const [client, asked] = recording({ desktop: false, pick: null })
  // The address of the former page leads to the catalogs.
  show(client, "/publishing")
  await waitFor(() => expect(window.location.pathname).toBe("/catalogs"))
  fireEvent.click(await screen.findByRole("button", { name: "Mine" }))
  expect(screen.queryByRole("link", { name: "Open Research Papers" })).toBeNull()
  fireEvent.click(screen.getByRole("link", { name: "Delta field recordings" }))
  fireEvent.click(await screen.findByRole("link", { name: /^Folders/ }))
  expect(await screen.findByText("/home/library/publish")).toBeTruthy()

  fireEvent.click(screen.getByRole("button", { name: "Publish a file" }))
  fireEvent.click(screen.getByRole("button", { name: "On the node’s machine", hidden: true }))
  fireEvent.change(screen.getByLabelText("File"), { target: { value: "/tmp/a.pdf" } })
  // A folder is picked by opening it, and a new one can be typed.
  const into = screen.getByLabelText("Folder in the catalog") as HTMLInputElement
  fireEvent.click(screen.getAllByRole("button", { name: "Browse", hidden: true })[1]!)
  fireEvent.click(await screen.findByRole("button", { name: "sound", hidden: true }))
  fireEvent.click(await screen.findByRole("button", { name: "1962", hidden: true }))
  await screen.findByText("There are no folders in here.")
  expect(screen.getAllByRole("dialog", { hidden: true }).at(-1)?.textContent).toMatch(
    /^Choose a folder in Delta field recordings/,
  )
  fireEvent.click(screen.getByRole("button", { name: "Choose", hidden: true }))
  expect(into.value).toBe("sound/1962")
  fireEvent.change(into, { target: { value: "reels/1962" } })
  fireEvent.click(screen.getByRole("button", { name: "Publish", hidden: true }))
  await waitFor(() =>
    expect(sent(asked, "publishFile")).toMatchObject({
      catalog: "06".repeat(32),
      file: "/tmp/a.pdf",
      folder: "reels/1962",
    }),
  )
  cleanup()
  // A catalog that others sign has neither.
  show(client, `/catalog/${"02".repeat(32)}`)
  await screen.findByRole("heading", { name: "Open Research Papers", level: 1 })
  expect(screen.queryByRole("button", { name: "Publish a file" })).toBeNull()
  expect(screen.queryByRole("link", { name: /^Folders/ })).toBeNull()
})

test("the overview leads to a publish folder whose files wait", async () => {
  const [client] = recording()
  show(client)
  await screen.findByText("2 files wait for a license")
  fireEvent.click(screen.getByRole("link", { name: "See the folder" }))
  expect(window.location.pathname).toBe(`/catalog/${"06".repeat(32)}/folders`)
})

test("a field that must be filled is marked, and one that may stay empty is not", async () => {
  const [client] = recording({ desktop: false })
  show(client, "/catalogs")
  fireEvent.click(await screen.findByRole("button", { name: "Create a catalog" }))
  expect(screen.getByLabelText("Name").getAttribute("aria-required")).toBe("true")
  expect(screen.getByText("Name", { selector: "label" }).className).toContain("required")
  cleanup()
  show(client, `/catalog/${OWN}`)
  fireEvent.click(await screen.findByRole("button", { name: "Publish a file" }))
  fireEvent.click(screen.getByRole("button", { name: "On the node’s machine", hidden: true }))
  expect(screen.getByLabelText("File").getAttribute("aria-required")).toBe("true")
  expect(screen.getByLabelText("Title").getAttribute("aria-required")).toBeNull()
  expect(screen.getByText("Title", { selector: "label" }).className).not.toContain("required")
})

test("the files of a publish folder go to another folder of the catalog", async () => {
  const [client, asked] = recording()
  show(client, `/catalog/${OWN}/folders`)
  fireEvent.click(await screen.findByRole("button", { name: "Folder in the catalog" }))
  const save = screen.getByRole("button", { name: "Save", hidden: true }) as HTMLButtonElement
  expect(save.disabled).toBe(true)
  const into = screen.getByRole("textbox", { name: "Folder in the catalog", hidden: true })
  fireEvent.change(into, { target: { value: "reels" } })
  fireEvent.click(save)
  await waitFor(() =>
    expect(sent(asked, "placeFolder")).toEqual({ path: "/home/library/publish", into: "reels" }),
  )
})

test("files of this computer go to a catalog or a publish folder of the node", async () => {
  // The desktop app shows its own node, whose machine is this computer.
  const [client, asked] = recording()
  show(client, `/catalog/${OWN}/folders`)
  fireEvent.click(await screen.findByRole("button", { name: "Publish a file" }))
  expect(screen.queryByRole("button", { name: "On the node’s machine", hidden: true })).toBeNull()
  const song = new File(["la la"], "song.txt")
  const hidden = new File(["x"], ".DS_Store")
  const chooseFiles = () =>
    fireEvent.change(screen.getByLabelText("Choose files", { selector: "input" }), {
      target: { files: [song, hidden] },
    })
  // Leaving the system's dialog without a file keeps this one open.
  const input = screen.getByLabelText("Choose files", { selector: "input" })
  fireEvent(input, new Event("cancel", { bubbles: true }))
  expect(screen.getByRole("dialog", { hidden: true })).toBeTruthy()
  chooseFiles()
  fireEvent.click(screen.getByRole("button", { name: "Publish", hidden: true }))
  await screen.findByText("The files are published.")
  const claim = { license: "CC-BY-4.0" }
  expect(sent(asked, "finishUploads")).toMatchObject({
    to: { catalog: { id: OWN, folder: "" } },
    claim,
    files: [{ name: "song.txt", size: 5 }],
  })
  fireEvent.click(screen.getByRole("button", { name: "Close" }))
  expect(screen.queryByText("The files are published.")).toBeNull()

  fireEvent.click(screen.getByRole("button", { name: "Add files" }))
  chooseFiles()
  fireEvent.click(screen.getByRole("button", { name: "Add", hidden: true }))
  await screen.findByText("The files are in the folder.")
  const order = sent(asked, "finishUploads") as { to: unknown; claim: unknown }
  expect(order.to).toEqual({ publishFolder: { path: "/home/library/publish", folder: "" } })
  expect(order.claim).toBeUndefined()
})

/** Drops files of the names on an element, and tells whether the page takes them. */
function drop(on: Element, ...names: string[]) {
  const items = names.map((name) => ({
    webkitGetAsEntry: () => ({
      name,
      isFile: true,
      fullPath: `/${name}`,
      file: (done: (file: File) => void) => done(new File(["x"], name)),
    }),
  }))
  const dataTransfer = { types: ["Files"], items, dropEffect: "" }
  // The cursor tells while the files are over the page.
  let taken = false
  for (const type of ["dragover", "drop"]) {
    const event = new Event(type, { bubbles: true, cancelable: true })
    fireEvent(on, Object.assign(event, { dataTransfer }))
    // The browser would leave the page and open the file otherwise.
    expect(event.defaultPrevented).toBe(true)
    if (type === "dragover") taken = dataTransfer.dropEffect === "copy"
  }
  return taken
}

test("files dropped anywhere on a page or a dialog are published", async () => {
  const [client, asked] = recording()
  show(client, `/catalog/${OWN}`)
  await screen.findByRole("button", { name: "Publish a file" })
  expect(drop(document.body, "a.txt")).toBe(true)
  const dialog = await screen.findByRole("dialog", { name: "Publish a file", hidden: true })
  expect(within(dialog).getByText("a.txt")).toBeTruthy()
  expect(drop(document.body, "b.txt")).toBe(true)
  await within(dialog).findByText("b.txt")
  fireEvent.click(within(dialog).getByRole("button", { name: "Publish", hidden: true }))
  await screen.findByText("The files are published.")
  expect(sent(asked, "finishUploads")).toMatchObject({
    to: { catalog: { id: OWN } },
    files: [{ name: "a.txt" }, { name: "b.txt" }],
  })
})

test("a node without a catalog of its own takes no dropped files, and keeps the page", async () => {
  const sample = sampleClient()
  const client: Client = {
    ...sample,
    call: async (method, params) => {
      const answer = await sample.call(method, params)
      if (method === "overview") {
        const overview = answer as Overview
        overview.catalogs = overview.catalogs.filter((catalog) => !catalog.published)
      }
      return answer
    },
  }
  show(client, "/catalogs")
  await screen.findByRole("heading", { name: "Catalogs", level: 1 })
  expect(drop(document.body, "a.txt")).toBe(false)
  expect(screen.queryByRole("dialog", { hidden: true })).toBeNull()
})

const PUBLISH = "/home/library/publish"
const EXCHANGE = "/media/usb/exchange"
const pick = (name: string) => fireEvent.click(screen.getByRole("checkbox", { name }))

test("files are renamed, moved to another folder, and deleted only after their count", async () => {
  const [client, asked] = recording()
  show(client, "/files")
  fireEvent.click(await screen.findByRole("link", { name: "tools" }))
  await screen.findByRole("checkbox", { name: "reel-viewer.py" })
  expect(new URLSearchParams(window.location.search).get("path")).toBe("tools")

  pick("reel-viewer.py")
  fireEvent.click(screen.getByRole("button", { name: "Rename" }))
  const name = screen.getByLabelText("New name")
  const submit = () =>
    screen.getAllByRole("button", { name: "Rename", hidden: true }).at(-1) as HTMLButtonElement
  fireEvent.change(name, { target: { value: "../viewer.py" } })
  expect(submit().disabled).toBe(true)
  fireEvent.change(name, { target: { value: "viewer.py" } })
  fireEvent.click(submit())
  await waitFor(() => expect(screen.queryByRole("dialog", { hidden: true })).toBeNull())
  expect(sent(asked, "renameFile")).toEqual({
    root: PUBLISH,
    path: "tools/reel-viewer.py",
    name: "viewer.py",
  })
  // The dialog of the file that is gone does not come back with the next one.
  pick("viewer.py")
  expect(screen.queryByRole("dialog", { hidden: true })).toBeNull()

  pick("reel-viewer.zip")
  expect(screen.getByText("2 selected")).toBeTruthy()
  fireEvent.click(screen.getByRole("button", { name: "Move" }))
  const here = () =>
    screen.getByRole("button", { name: "Move here", hidden: true }) as HTMLButtonElement
  // They are in this folder already.
  await waitFor(() => expect(screen.queryByText("There are no folders in here.")).toBeTruthy())
  expect(here().disabled).toBe(true)
  choose(
    within(screen.getByRole("dialog", { hidden: true })).getByRole("combobox", { hidden: true }),
    EXCHANGE,
  )
  fireEvent.click(await screen.findByRole("button", { name: "scans", hidden: true }))
  await waitFor(() => expect(here().disabled).toBe(false))
  fireEvent.click(here())
  await screen.findByText("This folder is empty.")
  expect(sent(asked, "moveFiles")).toMatchObject({
    root: PUBLISH,
    paths: ["tools/reel-viewer.zip", "tools/viewer.py"],
    to: { root: EXCHANGE, folder: "scans" },
  })

  // The way back leads to the folder above.
  fireEvent.click(screen.getByRole("link", { name: "publish" }))
  await screen.findByRole("checkbox", { name: "photos" })
  expect(screen.getByText("Select all")).toBeTruthy()
  pick("photos")
  pick("LICENSE")
  fireEvent.click(screen.getByRole("button", { name: "Delete" }))
  const dialog = within(screen.getByRole("dialog", { hidden: true }))
  const remove = dialog.getByRole("button", { name: "Delete", hidden: true }) as HTMLButtonElement
  expect(remove.disabled).toBe(true)
  await dialog.findByText("2 of these files are published")
  expect(dialog.getByText(/stay listed in Delta field recordings/)).toBeTruthy()
  fireEvent.click(remove)
  await waitFor(() => expect(screen.queryByRole("checkbox", { name: "photos" })).toBeNull())
  expect(sent(asked, "deleteFiles")).toMatchObject({ root: PUBLISH, paths: ["photos", "LICENSE"] })
  await waitFor(() => expect(screen.queryByRole("dialog", { hidden: true })).toBeNull())
})

test("a file that could not be moved is named with the reason", async () => {
  const sample = sampleClient()
  const [client] = recording({
    call: async (method, params) =>
      method === "uploadJob"
        ? ({ files: [{}, { error: "another file has this name" }] } as never)
        : sample.call(method, params),
  })
  show(client, `/files?${new URLSearchParams({ root: EXCHANGE, path: "scans" })}`)
  await screen.findByRole("checkbox", { name: "page-1.tif" })
  fireEvent.click(screen.getByRole("checkbox", { name: "Select all" }))
  fireEvent.click(screen.getByRole("button", { name: "Move" }))
  fireEvent.click(screen.getByRole("button", { name: "Folder above", hidden: true }))
  const here = await screen.findByRole("button", { name: "Move here", hidden: true })
  await waitFor(() => expect((here as HTMLButtonElement).disabled).toBe(false))
  fireEvent.click(here)
  const reason = await screen.findByText(/another file has this name/)
  expect(reason.textContent).toMatch(/^page-2.tif/)
})

test("files dropped on the page of files go to the folder it shows", async () => {
  const [client, asked] = recording()
  show(client, `/files?${new URLSearchParams({ root: PUBLISH, path: "reels" })}`)
  await screen.findByRole("checkbox", { name: "Harbour life, reel 1.mp4" })
  const add = async (name: string) => {
    expect(drop(document.body, name)).toBe(true)
    const dialog = within(await screen.findByRole("dialog", { name: "Add files", hidden: true }))
    fireEvent.click(dialog.getByRole("button", { name: "Add", hidden: true }))
    await screen.findByRole("checkbox", { name })
  }
  await add("a.txt")
  expect(sent(asked, "finishUploads")).toMatchObject({
    to: { publishFolder: { path: PUBLISH, folder: "reels" } },
    files: [{ name: "a.txt" }],
  })
  // A folder that publishes nothing takes them without a license.
  cleanup()
  show(client, `/files?${new URLSearchParams({ root: EXCHANGE })}`)
  await screen.findByRole("checkbox", { name: "to sort.txt" })
  await add("b.txt")
  expect(sent(asked, "finishUploads")).toMatchObject({
    to: { folder: { path: EXCHANGE, folder: "" } },
    files: [{ name: "b.txt" }],
  })
})

test("a license is set for waiting files, and for a folder with what is in it", async () => {
  const [client, asked] = recording()
  show(client, `/catalog/${OWN}/folders`)
  fireEvent.click(await screen.findByRole("button", { name: "Licenses" }))
  // The file beside this one says its license.
  const beside = await screen.findByRole("checkbox", { name: "atlas.pdf", hidden: true })
  expect((beside as HTMLInputElement).disabled).toBe(true)

  fireEvent.click(screen.getByRole("checkbox", { name: "reels", hidden: true }))
  fireEvent.click(screen.getByRole("checkbox", { name: /license of their own/, hidden: true }))
  fireEvent.click(screen.getByRole("button", { name: "Set license", hidden: true }))
  const folder = PUBLISH
  await waitFor(() =>
    expect(sent(asked, "declareLicense")).toEqual({
      folder,
      paths: ["reels"],
      claim: { license: "CC-BY-4.0" },
      replace: true,
    }),
  )

  asked.length = 0
  fireEvent.click(screen.getByRole("button", { name: /^new/, hidden: true }))
  const waiting = { name: "Select the waiting files", hidden: true }
  fireEvent.click(await screen.findByRole("button", waiting))
  fireEvent.click(screen.getByRole("button", { name: "Set license", hidden: true }))
  await waitFor(() =>
    expect(sent(asked, "declareLicense")).toMatchObject({
      folder,
      paths: ["new/notes.pdf", "new/reel-9.mp4"],
      replace: false,
    }),
  )
})

test("a new recovery key goes to the person, and one they have serves another catalog", async () => {
  const kept: [string, string][] = []
  const [client, asked] = recording({
    pick: null,
    keep: async (name, data) => {
      kept.push([name, data])
      return true
    },
  })
  const fill = async (name: string) => {
    fireEvent.click(await screen.findByRole("button", { name: "Create a catalog" }))
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: name } })
    fireEvent.change(screen.getByLabelText("Contact for complaints"), {
      target: { value: "a@example.org" },
    })
  }
  const create = () => screen.getByRole("button", { name: "Create", hidden: true })
  show(client, "/catalogs")
  await fill("River/Sea")
  fireEvent.click(create())
  // The dialog holds the key until the person goes on.
  fireEvent.click(await screen.findByRole("button", { name: "Save again", hidden: true }))
  await waitFor(() => expect(kept).toHaveLength(2))
  expect(kept[0]).toEqual(["River-Sea recovery.key", btoa("a made-up key")])
  expect(sent(asked, "createCatalog")).toMatchObject({ name: "River/Sea" })
  expect(sent(asked, "createCatalog")).not.toHaveProperty("recovery", expect.anything())

  cleanup()
  show(client, "/catalogs")
  await fill("Delta")
  fireEvent.click(screen.getByRole("button", { name: "Use a key I have", hidden: true }))
  expect((create() as HTMLButtonElement).disabled).toBe(true)
  const give = (length: number, name: string) =>
    fireEvent.change(screen.getByLabelText("File of the recovery key"), {
      target: { files: [new File([new Uint8Array(length)], name)] },
    })
  give(65, "photo.jpg")
  expect(await screen.findByText("photo.jpg is not a recovery key file.")).toBeTruthy()
  expect((create() as HTMLButtonElement).disabled).toBe(true)
  give(64, "old.key")
  await waitFor(() => expect((create() as HTMLButtonElement).disabled).toBe(false))
  fireEvent.click(create())
  await waitFor(() =>
    expect(sent(asked, "createCatalog")).toMatchObject({
      name: "Delta",
      recovery: { name: "old.key", data: btoa("\0".repeat(64)) },
    }),
  )
  expect(kept).toHaveLength(2)
})

test("keys cross the network only where nobody on the way can read them", () => {
  for (const address of ["https://node.example.org", "http://127.0.0.1:8433", "http://localhost"]) {
    expect(isPrivateWay(address), address).toBe(true)
  }
  for (const address of ["http://192.168.1.5:8433", "http://127.example.org", "http://node.lan"]) {
    expect(isPrivateWay(address), address).toBe(false)
  }
})

test("the app starts with the computer once the person asks for it", async () => {
  const startAlong = vi.fn(async () => {})
  const [client] = recording({
    system: { startsAlong: async () => false, startAlong, notify: async () => {} },
  })
  show(client, "/settings")
  const along = await screen.findByRole("switch", { name: "Start with the computer" })
  await waitFor(() => expect((along as HTMLButtonElement).disabled).toBe(false))
  fireEvent.click(along)
  await waitFor(() => expect(startAlong).toHaveBeenCalledWith(true))
})

test("a weak catalog and a new release are told through the system once", async () => {
  const sample = sampleClient()
  const notify = vi.fn(async () => {})
  const weak = { catalog: "02".repeat(32), holders: 12, needed: 40, belowTarget: 3, needsSource: 0 }
  const [client] = recording({
    system: { startsAlong: async () => false, startAlong: async () => {}, notify },
    call: async (method, params) => {
      const answer = await sample.call(method, params)
      return method === "overview" ? { ...(answer as object), weak: [weak] } : (answer as never)
    },
  } as Partial<Client>)
  show(client)
  await waitFor(() => expect(notify).toHaveBeenCalledTimes(2))
  const titles = (notify.mock.calls as unknown as [string, string][]).map(([title]) => title)
  expect(titles[0]).toMatch(/ has 12 of 40 holders$/)
  expect(titles[1]).toBe("Kimquy 9.0.0 is out")
  cleanup()
  show(client)
  await screen.findByRole("heading", { name: "Overview", level: 1 })
  expect(notify).toHaveBeenCalledTimes(2)
})
