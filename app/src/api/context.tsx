import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
} from 'react';
import type { Client } from './client';

const ClientContext = createContext<Client | null>(null);

export function ClientProvider({ client, children }: { client: Client; children: ReactNode }) {
  return <ClientContext value={client}>{children}</ClientContext>;
}

export function useClient(): Client {
  const client = useContext(ClientContext);
  if (!client) throw new Error('no client');
  return client;
}

export interface Loaded<T> {
  data: T | undefined;
  error: Error | undefined;
  /** Loads again, keeping what is shown until the answer is there. */
  reload: () => Promise<void>;
}

/**
 * Loads with `load` at first, when `key` changes, and with `live` each time
 * the node did something.
 */
export function useLoad<T>(key: string, load: (client: Client) => Promise<T>, live = true) {
  const client = useClient();
  const [loaded, setLoaded] = useState<{ key: string; data?: T; error?: Error }>({ key });
  const latest = useRef(load);
  latest.current = load;
  const wanted = useRef(key);
  wanted.current = key;

  const reload = useCallback(async () => {
    // An answer for another key came too late.
    const show = (next: { data?: T; error?: Error }) => {
      if (wanted.current === key)
        setLoaded((before) => ({ ...(before.key === key ? before : {}), key, ...next }));
    };
    try {
      show({ data: await latest.current(client), error: undefined });
    } catch (error) {
      show({ error: error as Error });
    }
  }, [client, key]);

  useEffect(() => {
    void reload();
    return live ? client.watch(() => void reload()) : undefined;
  }, [client, live, reload]);

  const current = loaded.key === key ? loaded : { key };
  return { data: current.data, error: current.error, reload } as Loaded<T>;
}
