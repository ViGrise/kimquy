// Where calls go: to the app's own process in the desktop app, through it to
// a node on another machine, or over HTTP to the node that served this page.

import { chosenNode } from './nodes';
import type { Calls } from './types';

type Method = keyof Calls;
type Params<M extends Method> = Calls[M][0];
type Answer<M extends Method> = Calls[M][1];

export interface Client {
  /** Whether paths are on this computer, so file dialogs can pick them. */
  desktop: boolean;
  /** The address of the remote node the desktop app shows; null for its own. */
  remote: string | null;
  call<M extends Method>(method: M, params: Params<M>): Promise<Answer<M>>;
  startNode(): Promise<void>;
  openFile(content: string): Promise<void>;
  saveFile(content: string, name: string): Promise<void>;
  /** Asks for a file or folder; null when the person gives none. */
  pick(what: 'file' | 'folder'): Promise<string | null>;
  pickNew(name: string): Promise<string | null>;
  /** Calls `changed` when the node did something. Returns how to stop. */
  watch(changed: () => void): () => void;
}

/** The page has no session; the address with the access token opens one. */
export class SignedOut extends Error {}

declare const __SAMPLE_DATA__: boolean;

async function desktopClient(): Promise<Client> {
  const [{ invoke }, { listen }, dialog] = await Promise.all([
    import('@tauri-apps/api/core'),
    import('@tauri-apps/api/event'),
    import('@tauri-apps/plugin-dialog'),
  ]);
  const fail = (reason: unknown): never => {
    throw new Error(String(reason));
  };
  const run = <T>(name: string, args?: Record<string, unknown>) =>
    invoke<T>(name, args).catch(fail) as Promise<T>;
  const remote = chosenNode();
  if (remote) {
    return {
      desktop: false,
      remote,
      call: (method, params) => run('remote_call', { url: remote, request: { method, params } }),
      startNode: async () => {},
      openFile: async (content) => {
        const out = await dialog.save({ defaultPath: content });
        if (out) await run('remote_save_file', { url: remote, content, out });
      },
      saveFile: async (content, name) => {
        const out = await dialog.save({ defaultPath: name });
        if (out) await run('remote_save_file', { url: remote, content, out });
      },
      pick: async () => null,
      pickNew: async () => null,
      watch: (changed) => {
        const timer = window.setInterval(() => {
          if (!document.hidden) changed();
        }, LOOK_AGAIN);
        return () => window.clearInterval(timer);
      },
    };
  }
  return {
    desktop: true,
    remote: null,
    call: (method, params) => run('call', { request: { method, params } }),
    startNode: () => run('start_node'),
    openFile: (content) => run('open_file', { content }),
    saveFile: async (content, name) => {
      const out = await dialog.save({ defaultPath: name });
      if (out) await run('save_file', { content, out });
    },
    pick: (what) => dialog.open({ directory: what === 'folder', multiple: false }),
    pickNew: (name) => dialog.save({ defaultPath: name }),
    watch: (changed) => {
      const listening = listen('node-changed', changed);
      return () => void listening.then((stop) => stop());
    },
  };
}

/** The access token in the page's address, when it has one. */
const tokenInAddress = () => window.location.hash.match(/^#([0-9a-f]{64})$/)?.[1];

/** Trades the token in the page's address for a session, and hides it. */
async function signIn() {
  // A browser that already shows this page does not load it again for a token.
  window.addEventListener('hashchange', () => {
    if (tokenInAddress()) window.location.reload();
  });
  const token = tokenInAddress();
  if (!token) return;
  window.history.replaceState(null, '', window.location.pathname);
  await post('/api/session', { token });
}

async function post(path: string, body: unknown): Promise<unknown> {
  const response = await fetch(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
  const answer = (await response.json().catch(() => null)) as { error?: string } | null;
  if (response.status === 401) throw new SignedOut(answer?.error);
  if (!response.ok) throw new Error(answer?.error ?? `the node answered ${response.status}`);
  return answer;
}

/** How often a page in a browser looks again. */
const LOOK_AGAIN = 15_000;

async function webClient(): Promise<Client> {
  await signIn();
  const download = async (content: string) => {
    window.location.assign(`/api/files/${content}`);
  };
  return {
    desktop: false,
    remote: null,
    call: (method, params) => post('/api/call', { method, params }) as Promise<never>,
    startNode: async () => {},
    openFile: download,
    saveFile: download,
    pick: async () => null,
    pickNew: async () => null,
    watch: (changed) => {
      const timer = window.setInterval(() => {
        if (!document.hidden) changed();
      }, LOOK_AGAIN);
      return () => window.clearInterval(timer);
    },
  };
}

export async function connect(): Promise<Client> {
  if ('__TAURI_INTERNALS__' in window) return desktopClient();
  if (__SAMPLE_DATA__) return (await import('./sample')).sampleClient();
  return webClient();
}
