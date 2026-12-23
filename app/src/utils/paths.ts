/** The names of a path below a folder, with `/` between them. */
export const pathBelow = (folder: string, name: string) => (folder ? `${folder}/${name}` : name)

/** The folder that a path below another is in; empty for the top one. */
export const folderOf = (path: string) =>
  path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : ""

/** The last name of a full path of the node's machine, whatever system it runs. */
export const lastName = (path: string) => path.split(/[\\/]/).findLast(Boolean) ?? path

/** The full path of what is at `below` in the folder at the full path `root`. */
export function fullPath(root: string, below: string): string {
  if (!below) return root
  const separator = /^([a-z]:)?\\/i.test(root) ? "\\" : "/"
  return root.replace(/[\\/]$/, "") + separator + below.replaceAll("/", separator)
}
