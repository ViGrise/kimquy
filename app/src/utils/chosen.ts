import type { Chosen } from "@/services/uploads/uploads.type"

/** Hidden files, such as those systems leave in folders, are not published. */
const isHidden = (path: string) => path.split("/").some((part) => part.startsWith("."))

/** The files a person chose, with their paths from the folder that was chosen. */
export const chosenFrom = (files: Iterable<File>): Chosen[] =>
  Array.from(files, (file) => ({ file, path: file.webkitRelativePath || file.name })).filter(
    ({ path }) => !isHidden(path),
  )

/** The files a person dropped, with those in dropped folders. */
export async function droppedFrom(items: DataTransferItemList): Promise<Chosen[]> {
  // The list empties once the event is over, so all entries are read first.
  const entries = Array.from(items, (item) => item.webkitGetAsEntry())
  const chosen: Chosen[] = []
  const add = async (entry: FileSystemEntry | null): Promise<void> => {
    if (!entry || isHidden(entry.name)) return
    if (entry.isFile) {
      const file = await new Promise<File>((resolve, reject) =>
        (entry as FileSystemFileEntry).file(resolve, reject),
      )
      chosen.push({ file, path: entry.fullPath.replace(/^\//, "") })
      return
    }
    const reader = (entry as FileSystemDirectoryEntry).createReader()
    for (;;) {
      // A folder is read a part at a time, and an empty part ends it.
      const part = await new Promise<FileSystemEntry[]>((resolve, reject) =>
        reader.readEntries(resolve, reject),
      )
      if (part.length === 0) return
      for (const inside of part) await add(inside)
    }
  }
  for (const entry of entries) await add(entry)
  return chosen
}

/** `more` added to `chosen`, where a path counts once. */
export const withMore = (chosen: Chosen[], more: Chosen[]): Chosen[] => [
  ...new Map([...chosen, ...more].map((one) => [one.path, one])).values(),
]
