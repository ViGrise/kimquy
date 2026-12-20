// The nodes the app can switch to: its own, and nodes on other machines that
// serve the web interface. The desktop app keeps their tokens and calls them
// itself; a browser opens each one's own web interface.

/** A node on another machine. */
export interface RemoteNode {
  name: string;
  /** The address of its web interface, such as http://192.0.2.5:8433. */
  url: string;
}

const CHOSEN = 'kimquy.node';

/** The address of the node the desktop app shows; null for its own, and in a browser. */
export function chosenNode(): string | null {
  return inDesktopApp() ? window.localStorage.getItem(CHOSEN) : null;
}

/**
 * Shows the node at `url`, or the app's own node for null. The desktop app
 * starts over with it; a browser opens that node's web interface.
 */
export function chooseNode(url: string | null) {
  if (!inDesktopApp()) {
    const node = saved().find((n) => n.url === url);
    if (node) window.location.assign(`${node.url}/#${node.token}`);
    return;
  }
  if (url) window.localStorage.setItem(CHOSEN, url);
  else window.localStorage.removeItem(CHOSEN);
  window.location.assign('/');
}

const inDesktopApp = () => '__TAURI_INTERNALS__' in window;

async function invoke<T>(name: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(name, args).catch((reason: unknown) => {
    throw new Error(String(reason));
  });
}

// A page in a browser keeps the nodes in the browser's storage for this
// node's address, and switches by opening the other node's own web
// interface, which signs in with the token after #.
const SAVED = 'kimquy.nodes';
interface Saved extends RemoteNode {
  token: string;
}
const saved = (): Saved[] => {
  try {
    return JSON.parse(window.localStorage.getItem(SAVED) ?? '[]') as Saved[];
  } catch {
    return [];
  }
};
const keep = (nodes: Saved[]) => window.localStorage.setItem(SAVED, JSON.stringify(nodes));

/** The address and token in the line `kimquy run` prints for its web interface. */
export function readAddress(address: string): { url: string; token: string } {
  const line = address.trim().replace(/^web\s+/, '');
  const [url = '', token = ''] = line.split('#');
  if (!/^[0-9a-f]{64}$/i.test(token.trim())) {
    throw new Error(
      'The address needs the access token after #; copy the whole line kimquy run prints.',
    );
  }
  if (!/^https?:\/\/[^/]+/i.test(url.trim())) {
    throw new Error('The address starts with http:// or https://.');
  }
  return { url: url.trim().replace(/\/+$/, ''), token: token.trim().toLowerCase() };
}

export async function listNodes(): Promise<RemoteNode[]> {
  if (inDesktopApp()) return invoke<RemoteNode[]>('nodes');
  return saved().map(({ name, url }) => ({ name, url }));
}

/** Adds the node whose web address `kimquy run` printed; the desktop app checks that it answers. */
export async function addNode(name: string, address: string): Promise<RemoteNode> {
  if (inDesktopApp()) return invoke<RemoteNode>('add_node', { name, address });
  const { url, token } = readAddress(address);
  const node = { name: name.trim() || url, url, token };
  keep([...saved().filter((n) => n.url !== url), node]);
  return { name: node.name, url };
}

export async function removeNode(url: string): Promise<void> {
  if (inDesktopApp()) return invoke<void>('remove_node', { url });
  keep(saved().filter((n) => n.url !== url));
}

/** Whether an address sends its token unencrypted over a network. */
export function sentInTheClear(address: string): boolean {
  const match = address.trim().match(/^(?:web\s+)?http:\/\/(\[[^\]]+\]|[^/:#]+)/i);
  if (!match) return false;
  const host = (match[1] ?? '').toLowerCase();
  return !(host === 'localhost' || host.startsWith('127.') || host === '[::1]');
}
