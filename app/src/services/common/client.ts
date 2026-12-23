// Where calls go: to the app's own process in the desktop app, through it to
// a node on another machine, or over HTTP to the node that served this page.
import { chosenNode, inDesktopApp } from "@/services/nodes/nodes.service"
import { isPrivateWay, saveBase64 } from "@/utils/files"
import { LOOK_AGAIN, NODE_CHANGED_EVENT } from "./client.constant"
import type { Client } from "./client.type"

/** The page has no session; the address with the access token opens one. */
export class SignedOut extends Error {}

/** Calls `changed` every while the page is shown. Returns how to stop. */
function lookAgain(changed: () => void): () => void {
  const timer = window.setInterval(() => {
    if (!document.hidden) changed()
  }, LOOK_AGAIN)
  return () => window.clearInterval(timer)
}

async function desktopClient(): Promise<Client> {
  const [{ invoke }, { listen }, dialog] = await Promise.all([
    import("@tauri-apps/api/core"),
    import("@tauri-apps/api/event"),
    import("@tauri-apps/plugin-dialog"),
  ])
  const fail = (reason: unknown): never => {
    throw new Error(String(reason))
  }
  const run = <T>(name: string, args?: Record<string, unknown>) =>
    invoke<T>(name, args).catch(fail) as Promise<T>
  const remote = chosenNode()
  if (remote) {
    const save = async (content: string, name: string) => {
      const out = await dialog.save({ defaultPath: name })
      if (out) await run("remote_save_file", { url: remote, content, out })
      return out !== null
    }
    return {
      desktop: false,
      remote,
      call: (method, params) => run("remote_call", { url: remote, request: { method, params } }),
      startNode: async () => {},
      openFile: async (content) => void (await save(content, content)),
      saveFile: save,
      pick: null,
      keep: isPrivateWay(remote)
        ? async (name, data) => {
            const out = await dialog.save({ defaultPath: name })
            if (out) await run("save_key", { data, out })
            return out !== null
          }
        : null,
      watch: lookAgain,
    }
  }
  return {
    desktop: true,
    remote: null,
    call: (method, params) => run("call", { request: { method, params } }),
    startNode: () => run("start_node"),
    openFile: (content) => run("open_file", { content }),
    saveFile: async (content, name) => {
      const out = await dialog.save({ defaultPath: name })
      if (out) await run("save_file", { content, out })
      return out !== null
    },
    pick: (kind, from) =>
      kind === "new"
        ? dialog.save({ defaultPath: from })
        : dialog.open({
            directory: kind === "folder",
            multiple: false,
            defaultPath: from || undefined,
          }),
    keep: null,
    watch: (changed) => {
      const listening = listen(NODE_CHANGED_EVENT, changed)
      return () => void listening.then((stop) => stop())
    },
  }
}

/** The access token in the page's address, when it has one. */
const tokenInAddress = () => window.location.hash.match(/^#([0-9a-f]{64})$/)?.[1]

/** Trades the token in the page's address for a session, and hides it. */
async function signIn() {
  // A browser that already shows this page does not load it again for a token.
  window.addEventListener("hashchange", () => {
    if (tokenInAddress()) window.location.reload()
  })
  const token = tokenInAddress()
  if (!token) return
  window.history.replaceState(null, "", window.location.pathname)
  await post("/api/session", { token })
}

export async function post(path: string, body: unknown): Promise<unknown> {
  const response = await fetch(path, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  })
  const answer = (await response.json().catch(() => null)) as { error?: string } | null
  if (response.status === 401) throw new SignedOut(answer?.error)
  if (!response.ok) throw new Error(answer?.error ?? `the node answered ${response.status}`)
  return answer
}

async function webClient(): Promise<Client> {
  await signIn()
  const download = async (content: string, name = "") => {
    // As a link to a download, a failure leaves the page as it is.
    const link = document.createElement("a")
    link.href = `/api/files/${content}`
    link.download = name
    link.click()
    return true
  }
  return {
    desktop: false,
    remote: null,
    call: (method, params) => post("/api/call", { method, params }) as Promise<never>,
    startNode: async () => {},
    openFile: async (content) => void (await download(content)),
    saveFile: download,
    pick: null,
    keep: window.isSecureContext
      ? async (name, data) => {
          saveBase64(name, data)
          return true
        }
      : null,
    watch: lookAgain,
  }
}

export async function connect(): Promise<Client> {
  if (inDesktopApp()) return desktopClient()
  if (import.meta.env.SAMPLE_DATA) return (await import("./sample")).sampleClient()
  return webClient()
}
