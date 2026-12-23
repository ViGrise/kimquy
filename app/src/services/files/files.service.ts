import { NodeAway } from "@/services/common/client"
import type { Client } from "@/services/common/client.type"
import { FIRST_ASK, LAST_ASK, PATIENCE } from "./files.constant"
import type { FileListing, FileRoot, FolderPlace, Measured, NotDone } from "./files.type"

export const listRoots = (client: Client): Promise<FileRoot[]> =>
  client.call("fileRoots", undefined)

export const listFiles = (
  client: Client,
  root: string,
  path: string,
  skip: number,
): Promise<FileListing> => client.call("listFiles", { root, path, skip })

export const makeFolder = (client: Client, root: string, path: string): Promise<unknown> =>
  client.call("makeFolder", { root, path })

export const renameFile = (
  client: Client,
  root: string,
  path: string,
  name: string,
): Promise<unknown> => client.call("renameFile", { root, path, name })

export const measureFiles = (client: Client, root: string, paths: string[]): Promise<Measured> =>
  client.call("measureFiles", { root, paths })

export const moveFiles = (client: Client, root: string, paths: string[], to: FolderPlace) =>
  runJob(client, paths, (attempt) => client.call("moveFiles", { root, paths, to, attempt }))

export const deleteFiles = (client: Client, root: string, paths: string[]) =>
  runJob(client, paths, (attempt) => client.call("deleteFiles", { root, paths, attempt }))

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms))

/** Has the node do something with `paths`, waits for its end, and answers what could not be done. */
async function runJob(
  client: Client,
  paths: string[],
  start: (attempt: string) => Promise<{ job: string }>,
): Promise<NotDone[]> {
  // The same attempt sent twice, after an answer was lost, is one job.
  const attempt = `${Date.now()} ${Math.random()}`
  const insist = async <T>(call: () => Promise<T>): Promise<T> => {
    const latest = Date.now() + PATIENCE
    for (;;) {
      try {
        return await call()
      } catch (e) {
        if (!(e instanceof NodeAway) || Date.now() > latest) throw e
        await wait(LAST_ASK)
      }
    }
  }
  const { job } = await insist(() => start(attempt))
  for (let pause = FIRST_ASK; ; pause = Math.min(LAST_ASK, pause * 2)) {
    const { files } = await insist(() => client.call("uploadJob", { job }))
    if (files) {
      return files.flatMap(({ error }, i) => (error ? [{ path: paths[i] ?? "", error }] : []))
    }
    await wait(pause)
  }
}
