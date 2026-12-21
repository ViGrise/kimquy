/** A node on another machine. */
export interface RemoteNode {
  name: string
  /** The address of its web interface, such as http://192.0.2.5:8433. */
  url: string
}

/** A remote node as a browser keeps it, with the token of its web interface. */
export interface SavedNode extends RemoteNode {
  token: string
}
