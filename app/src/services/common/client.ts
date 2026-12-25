// Where calls go: to the app's own process in the desktop app, through it to
// a node on another machine, or over HTTP to the node that served this page.
import { chosenNode, inDesktopApp } from "@/services/nodes/nodes.service"
import type { Piece, Sent } from "@/services/uploads/uploads.type"
import { isPrivateWay, saveBase64 } from "@/utils/files"
import { fileName } from "@/utils/format"
import { LOOK_AGAIN, LOOK_AGAIN_TOLD, NODE_CHANGED_EVENT } from "./client.constant"
import type { Client, SystemWay } from "./client.type"
import { listenToServer } from "./listen"

/** The page has no session; the address with the access token opens one. */
export class SignedOut extends Error {}

/** The node, or a proxy on the way, did not answer; it may a moment later. */
export class NodeAway extends Error {}

/** What the answer to a piece of a file says. */
function sent(status: number, body: string): Sent {
  let answer: { here?: number; error?: string } | null = null
  try {
    answer = JSON.parse(body)
  } catch {
    // A proxy answers with a page of its own.
  }
  const error = answer?.error ?? `the node answered ${status}`
  if ((status === 200 || status === 409) && answer?.here !== undefined) return answer.here
  if (status === 413) return "tooLarge"
  if (status === 401) throw new SignedOut(error)
  if (status === 0 || status === 408 || status === 429 || status >= 500) throw new NodeAway(error)
  throw new Error(error)
}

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
    const text = String(reason)
    // The app's process makes the requests to a node on another machine.
    const away = /cannot be reached|the node answered 5\d\d$/.test(text)
    throw away ? new NodeAway(text) : new Error(text)
  }
  const run = <T>(name: string, args?: Record<string, unknown>) =>
    invoke<T>(name, args).catch(fail) as Promise<T>
  const system: SystemWay = {
    startsAlong: () => run("starts_with_system"),
    startAlong: (on) => run("start_with_system", { on }),
    notify: (title, body) => run("notify", { title, body }),
  }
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
      saveFolderFile: async (root, path) => {
        const out = await dialog.save({ defaultPath: fileName(path) })
        if (out) await run("remote_save_folder_file", { url: remote, root, path, out })
        return out !== null
      },
      openFolderFile: null,
      showFolderFile: null,
      pick: null,
      keep: isPrivateWay(remote)
        ? async (name, data) => {
            const out = await dialog.save({ defaultPath: name })
            if (out) await run("save_key", { data, out })
            return out !== null
          }
        : null,
      send: async ({ id, at, data }) => {
        const piece = new Uint8Array(await data.arrayBuffer())
        const headers = { node: remote, upload: id, at: String(at) }
        const answer = await invoke<{ status: number; body: string }>("remote_upload", piece, {
          headers,
        }).catch(fail)
        return sent(answer.status, answer.body)
      },
      terminal: { browse: () => run("open_remote_terminal", { url: remote }) },
      read: null,
      system,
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
    saveFolderFile: async (root, path) => {
      const out = await dialog.save({ defaultPath: fileName(path) })
      if (out) await run("save_folder_file", { root, path, out })
      return out !== null
    },
    openFolderFile: (root, path) => run("open_folder_file", { root, path }),
    showFolderFile: (root, path) => run("show_folder_file", { root, path }),
    pick: (kind, from) =>
      kind === "new"
        ? dialog.save({ defaultPath: from })
        : dialog.open({
            directory: kind === "folder",
            multiple: false,
            defaultPath: from || undefined,
          }),
    keep: null,
    send: async ({ id, at, data }) => {
      const piece = new Uint8Array(await data.arrayBuffer())
      const headers = { upload: id, at: String(at) }
      const answer = await invoke<{ here?: number }>("add_piece", piece, { headers }).catch(fail)
      if (answer.here === undefined) throw new NodeAway("an earlier piece is being written")
      return answer.here
    },
    terminal: null,
    read: null,
    system,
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
  }).catch((e: Error) => {
    throw new NodeAway(e.message)
  })
  const answer = (await response.json().catch(() => null)) as { error?: string } | null
  if (response.status === 401) throw new SignedOut(answer?.error)
  if (!response.ok) {
    if (answer?.error) throw new Error(answer.error)
    const text = `the node answered ${response.status}`
    throw response.status >= 500 ? new NodeAway(text) : new Error(text)
  }
  return answer
}

/** The bytes of a file at `address`, whole. */
export async function readFile(address: string): Promise<Blob> {
  const response = await fetch(address).catch((e: Error) => {
    throw new NodeAway(e.message)
  })
  if (response.status === 401) throw new SignedOut()
  if (!response.ok) {
    const answer = (await response.json().catch(() => null)) as { error?: string } | null
    throw new Error(answer?.error ?? `the node answered ${response.status}`)
  }
  return response.blob()
}

/** Sends a piece of a file. Only this kind of request tells how far it is. */
const put = ({ id, at, data, progress, signal }: Piece): Promise<Sent> =>
  new Promise((resolve, reject) => {
    const request = new XMLHttpRequest()
    const stop = () => request.abort()
    request.open("PUT", `/api/uploads/${id}/${at}`)
    request.setRequestHeader("Content-Type", "application/octet-stream")
    request.upload.onprogress = (event) => progress(event.loaded)
    request.onloadend = () => {
      signal.removeEventListener("abort", stop)
      try {
        resolve(sent(request.status, request.responseText))
      } catch (e) {
        reject(e)
      }
    }
    signal.addEventListener("abort", stop)
    request.send(data)
  })

/** A socket to a shell of the node's machine, beside the page's own address. */
const openTerminal = () => {
  const address = new URL("/api/terminal", window.location.href)
  address.protocol = address.protocol === "https:" ? "wss:" : "ws:"
  return new WebSocket(address)
}

async function webClient(): Promise<Client> {
  await signIn()
  const download = async (href: string, name = "") => {
    // As a link to a download, a failure leaves the page as it is.
    const link = document.createElement("a")
    link.href = href
    link.download = name
    link.click()
    return true
  }
  return {
    desktop: false,
    remote: null,
    call: (method, params) => post("/api/call", { method, params }) as Promise<never>,
    startNode: async () => {},
    openFile: async (content) => void (await download(`/api/files/${content}`)),
    saveFile: (content, name) => download(`/api/files/${content}`, name),
    saveFolderFile: (root, path) =>
      download(`/api/folder-files?${new URLSearchParams({ root, path })}`, fileName(path)),
    openFolderFile: null,
    showFolderFile: null,
    pick: null,
    keep: window.isSecureContext
      ? async (name, data) => {
          saveBase64(name, data)
          return true
        }
      : null,
    send: put,
    terminal: { connect: openTerminal },
    read: (content) => readFile(`/api/files/${content}`),
    system: null,
    watch: (changed) => listenToServer(changed, { told: LOOK_AGAIN_TOLD, untold: LOOK_AGAIN }),
  }
}

export async function connect(): Promise<Client> {
  if (inDesktopApp()) return desktopClient()
  if (import.meta.env.SAMPLE_DATA) return (await import("./sample")).sampleClient()
  return webClient()
}
