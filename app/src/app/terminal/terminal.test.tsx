import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react"
import { afterEach, beforeAll, expect, test, vi } from "vitest"
import { App } from "@/app"
import type { Client } from "@/services/common/client.type"
import { sampleClient } from "@/services/common/sample"
import { sampleSocket } from "@/services/common/sample.terminal"
import { codeOf, withControl } from "./keys"

beforeAll(() => {
  // What the terminal needs of a browser and jsdom lacks.
  vi.stubGlobal("matchMedia", () => ({
    matches: false,
    addListener: () => {},
    removeListener: () => {},
    addEventListener: () => {},
    removeEventListener: () => {},
  }))
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  )
  HTMLCanvasElement.prototype.getContext = () => null
})
afterEach(cleanup)

const show = (path: string, changes: Partial<Client> = {}) => {
  window.history.replaceState(null, "", path)
  const client: Client = {
    ...sampleClient(),
    desktop: false,
    terminal: { connect: sampleSocket },
    ...changes,
  }
  render(<App client={client} />)
  return client
}

const enter = async (token: string) => {
  fireEvent.change(await screen.findByLabelText("Access token"), { target: { value: token } })
  fireEvent.click(screen.getByRole("button", { name: "Open the terminal" }))
}

test("a wrong token is told and is not kept, and a right one opens a shell to its end", async () => {
  const sockets: WebSocket[] = []
  show("/terminal", {
    terminal: {
      connect: () => {
        const socket = sampleSocket()
        sockets.push(socket)
        return socket
      },
    },
  })
  await enter("0".repeat(64))
  await screen.findByText("That is not the node’s access token.", undefined, { timeout: 5000 })
  expect((screen.getByLabelText("Access token") as HTMLInputElement).value).toBe("")
  // The whole address that the node printed is at hand sooner than the file.
  await enter(`http://127.0.0.1:8433/#${"ab".repeat(32)}`)
  await screen.findByText("/bin/sample")
  expect(screen.queryByLabelText("Access token")).toBeNull()

  // The shell would end with the page, so the page asks.
  fireEvent.click(screen.getByRole("link", { name: "Explore" }))
  fireEvent.click(await screen.findByRole("button", { name: "Stay here", hidden: true }))
  expect(window.location.pathname).toBe("/terminal")

  sockets.at(-1)?.send(new TextEncoder().encode("exit\r"))
  await screen.findByText("The terminal session ended with code 0")
  fireEvent.click(screen.getByRole("button", { name: "Open another terminal" }))
  await screen.findByLabelText("Access token")
})

test("a shell ends with its page, which the browser may keep to show again", async () => {
  show("/terminal")
  await enter("ab".repeat(32))
  await screen.findByText("/bin/sample")
  fireEvent(window, new Event("pagehide"))
  await screen.findByRole("button", { name: "Open another terminal" })
})

test("only a node that offers a terminal has it in the menu", async () => {
  const { call } = sampleClient()
  show("/terminal", {
    call: (method, params) =>
      method === "terminal"
        ? Promise.resolve({ enabled: false, config: "/etc/kimquy.toml" } as never)
        : call(method, params),
  })
  await screen.findByText("/etc/kimquy.toml")
  expect(screen.queryByRole("link", { name: "Terminal" })).toBeNull()
  cleanup()
  show("/", { terminal: null })
  await screen.findByRole("link", { name: "Network" })
  expect(screen.queryByRole("link", { name: "Terminal" })).toBeNull()
  cleanup()
  const browse = vi.fn(async () => {})
  show("/", { terminal: { browse } })
  fireEvent.click(await screen.findByRole("link", { name: "Terminal" }))
  fireEvent.click(await screen.findByRole("button", { name: "Open in the browser" }))
  await waitFor(() => expect(browse).toHaveBeenCalled())
})

test("an option of the node's machine is shown and cannot be changed from the web", async () => {
  show("/settings/web")
  const control = await screen.findByRole("switch", { name: "web.terminal" })
  expect((control as HTMLButtonElement).disabled).toBe(true)
  expect(control.getAttribute("aria-checked")).toBe("true")
  cleanup()
  // The desktop app changes the file of its own node, on the same machine.
  show("/settings/web", { desktop: true, terminal: null })
  const own = await screen.findByRole("switch", { name: "web.terminal" })
  expect((own as HTMLButtonElement).disabled).toBe(false)
})

test("keys on the screen send what a keyboard would", () => {
  expect(codeOf("up", false)).toBe("\x1b[A")
  expect(codeOf("left", true)).toBe("\x1bOD")
  expect([..."cC[ ?"].map(withControl)).toEqual(["\x03", "\x03", "\x1b", "\0", "\x7f"])
  expect(withControl("é")).toBe("é")
  expect(withControl("pasted")).toBe("pasted")
})
