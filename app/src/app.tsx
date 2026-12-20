import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { SignedOut } from './api/client';
import { useClient, useLoad } from './api/context';
import type { AppState, Catalog, Changed, Overview, Status } from './api/types';
import { CatalogPage } from './pages/catalog';
import { ExplorePage } from './pages/explore';
import { NetworkPage } from './pages/network';
import { OverviewPage } from './pages/overview';
import { PublishingPage } from './pages/publishing';
import { SettingsPage } from './pages/settings';
import { StoragePage } from './pages/storage';
import { useRoute } from './route';
import { Icon, type IconName, Mark } from './ui/icons';
import { ActionButton, Note, Page } from './ui/kit';
import { NodeSwitcher } from './ui/nodes';
import { inDesktopWindow, WindowButtons, type WindowFrame, windowFrame } from './ui/titlebar';

const PAGES: [path: string, name: string, icon: IconName][] = [
  ['overview', 'Overview', 'grid'],
  ['explore', 'Explore', 'search'],
  ['storage', 'Storage', 'disk'],
  ['publishing', 'Publishing', 'folder'],
  ['network', 'Network', 'nodes'],
  ['settings', 'Settings', 'gear'],
];

/** What every page shares. */
interface Shared {
  state: AppState;
  overview: Overview;
  /** The status of each followed or published catalog, as far as asked. */
  statuses: Record<string, Status | undefined>;
  checkStatus: (catalog: string) => Promise<void>;
  /** Runs a change, says what came of it, and shows the new state. */
  change: (change: () => Promise<Changed>, done: string) => Promise<void>;
  say: (message: string) => void;
}

const SharedContext = createContext<Shared | null>(null);

export function useShared(): Shared {
  const shared = useContext(SharedContext);
  if (!shared) throw new Error('outside the app');
  return shared;
}

export const catalogName = (catalog: Catalog | undefined, id: string | null) =>
  catalog?.name || (id ? `Catalog ${id.slice(0, 8)}` : '');

/** How old a status may be before it is asked again: it asks every holder. */
const STATUS_AGE = 10 * 60_000;

function useStatuses(catalogs: Catalog[]) {
  const client = useClient();
  const [statuses, setStatuses] = useState<Record<string, Status | undefined>>({});
  // When each catalog was asked about, and with how many entries.
  const asked = useRef(new Map<string, { at: number; entries: string }>());
  const checkStatus = useCallback(
    async (catalog: string, entries = '') => {
      asked.current.set(catalog, { at: Date.now(), entries });
      const status = await client.call('status', { catalog });
      setStatuses((before) => ({ ...before, [catalog]: status }));
    },
    [client],
  );
  const due = catalogs
    .filter((c) => c.kind === 'content')
    .map((c) => `${c.id}:${c.entries}`)
    .join(' ');
  useEffect(() => {
    let stopped = false;
    const check = async () => {
      // One at a time, so a node with many catalogs is not asked for all at once.
      for (const [id = '', entries] of due.split(' ').map((c) => c.split(':'))) {
        if (stopped) return;
        const before = asked.current.get(id);
        const fresh = before && Date.now() - before.at < STATUS_AGE;
        if (!id || (fresh && (!before.entries || before.entries === entries))) continue;
        // A catalog whose status fails is asked again when it is due.
        await checkStatus(id, entries).catch(() => {});
      }
    };
    void check();
    const timer = window.setInterval(check, 60_000);
    return () => {
      stopped = true;
      window.clearInterval(timer);
    };
  }, [due, checkStatus]);
  return { statuses, checkStatus };
}

export function App() {
  const client = useClient();
  const route = useRoute();
  const state = useLoad('state', (c) => c.call('state', undefined));
  const running = state.data?.node.state === 'running';
  const overview = useLoad(`overview ${running}`, async (c) =>
    running ? c.call('overview', undefined) : undefined,
  );
  const { statuses, checkStatus } = useStatuses(overview.data?.catalogs ?? []);
  const [message, setMessage] = useState('');

  useEffect(() => {
    if (!message) return;
    const timer = window.setTimeout(() => setMessage(''), 6000);
    return () => window.clearTimeout(timer);
  }, [message]);

  // The desktop app shows no browser menu on a right click, except where text
  // is edited, which keeps cut, copy and paste.
  useEffect(() => {
    if (!inDesktopWindow()) return;
    const block = (event: MouseEvent) => {
      const target = event.target as HTMLElement | null;
      if (!target?.closest('input, textarea, [contenteditable="true"]')) event.preventDefault();
    };
    document.addEventListener('contextmenu', block);
    return () => document.removeEventListener('contextmenu', block);
  }, []);

  // A node that starts in a browser's view sends no event when it is ready.
  useEffect(() => {
    if (running || client.desktop) return;
    const timer = window.setInterval(() => void state.reload(), 1000);
    return () => window.clearInterval(timer);
  }, [running, client, state.reload]);

  const reloadState = state.reload;
  const reloadOverview = overview.reload;
  const change = useCallback(
    async (run: () => Promise<Changed>, done: string) => {
      const { restartNeeded } = await run();
      setMessage(restartNeeded ? `${done} Restart the node to use it.` : done);
      await Promise.all([reloadState(), reloadOverview()]);
    },
    [reloadState, reloadOverview],
  );

  const shared = useMemo<Shared | null>(
    () =>
      state.data && overview.data
        ? {
            state: state.data,
            overview: overview.data,
            statuses,
            checkStatus,
            change,
            say: setMessage,
          }
        : null,
    [state.data, overview.data, statuses, checkStatus, change],
  );

  if (state.error instanceof SignedOut) return <SignedOutPage />;
  const [page = 'overview', argument] = route;

  let content: ReactNode;
  if (state.data?.node.state === 'failed') {
    content = (
      <Page title="The node stopped">
        <div className="max-w-2xl">
          <Note tone="bad" title={state.data.node.reason}>
            <p>
              Its settings are in {state.data.config}. Correct what is wrong, then start it again.
            </p>
            <div>
              <ActionButton look="main" action={() => client.startNode()}>
                Start the node
              </ActionButton>
            </div>
          </Note>
        </div>
      </Page>
    );
  } else if (!shared) {
    const trouble = state.error ?? overview.error;
    content = (
      <Page title={trouble ? 'The node does not answer' : 'Starting the node'}>
        <p className="text-muted">
          {trouble
            ? trouble.message
            : 'It opens its store and looks for other nodes. This takes a few seconds.'}
        </p>
      </Page>
    );
  } else {
    content = (
      <SharedContext value={shared}>
        {page === 'explore' ? (
          <ExplorePage />
        ) : page === 'catalog' && argument ? (
          <CatalogPage key={argument} id={argument} />
        ) : page === 'storage' ? (
          <StoragePage />
        ) : page === 'publishing' ? (
          <PublishingPage />
        ) : page === 'network' ? (
          <NetworkPage />
        ) : page === 'settings' ? (
          <SettingsPage />
        ) : (
          <OverviewPage />
        )}
      </SharedContext>
    );
  }

  const frame = windowFrame();
  return (
    <div className="flex h-screen max-md:flex-col" data-frame={frame}>
      <WindowButtons frame={frame} />
      <Sidebar
        frame={frame}
        page={page}
        state={state.data}
        overview={overview.data}
        say={setMessage}
      />
      {content}
      <div
        role="status"
        aria-live="polite"
        className={`pointer-events-none fixed right-4 bottom-4 max-w-md border-l-3 border-forest-500 bg-forest-900 px-3 py-2 text-sm text-mint-100 transition-opacity ${message ? 'opacity-100' : 'opacity-0'}`}
      >
        {message}
      </div>
    </div>
  );
}

function Sidebar({
  frame,
  page,
  state,
  overview,
  say,
}: {
  frame: WindowFrame;
  page: string;
  state: AppState | undefined;
  overview: Overview | undefined;
  say: (message: string) => void;
}) {
  const node = state?.node;
  const online = node?.state === 'running';
  const invite = overview?.invite;
  const text = !node
    ? 'Looking for the node'
    : online
      ? 'This node is running'
      : node.state === 'starting'
        ? 'Starting'
        : 'Stopped';
  const shown = page === 'catalog' ? 'explore' : page;
  return (
    <aside
      data-tauri-drag-region={frame === 'native' ? undefined : true}
      className="flex w-46 shrink-0 flex-col gap-4 overflow-y-auto bg-forest-950 pt-4 text-[#d7e4d9] max-md:w-full max-md:flex-row max-md:items-center max-md:gap-3 max-md:px-3 max-md:py-1.5"
    >
      <div className="flex items-center gap-2.5 px-3 max-md:px-0">
        <Mark />
        <strong className="font-display text-xl font-bold tracking-[-0.4px] text-[#f2f7f2] max-md:hidden">
          kimquy
        </strong>
      </div>
      <NodeSwitcher />
      <nav aria-label="Main" className="flex flex-col max-md:flex-row">
        {PAGES.map(([path, name, icon]) => (
          <a
            key={path}
            href={`/${path}`}
            aria-current={shown === path ? 'page' : undefined}
            className={`flex min-h-[max(32px,var(--spacing-control))] items-center gap-2.5 border-l-3 px-3 font-medium max-md:border-l-0 ${shown === path ? 'border-mint-200 bg-forest-750 text-white' : 'border-transparent text-[#c6d6ca] hover:bg-forest-850'}`}
          >
            <span className={shown === path ? 'text-mint-200' : 'text-[#9eb8a5]'}>
              <Icon name={icon} />
            </span>
            <span className="max-lg:max-md:sr-only">{name}</span>
          </a>
        ))}
      </nav>
      <div className="mt-auto flex flex-col gap-1.5 border-t border-forest-700 p-3 text-sm max-md:hidden">
        <div className="flex items-center gap-2">
          <span
            className={`size-2 ${online ? 'bg-[#6bc58a]' : node?.state === 'failed' ? 'bg-bad' : 'bg-warn'}`}
          />
          <strong className="font-semibold text-[#f2f7f2]">{text}</strong>
        </div>
        {online && overview && (
          <span className="text-[#b9cdbe]">
            {overview.contacts === 0
              ? 'It knows no other node yet'
              : `It knows ${overview.contacts} other ${overview.contacts === 1 ? 'node' : 'nodes'}`}
          </span>
        )}
        {invite && (
          <button
            type="button"
            onClick={() =>
              navigator.clipboard.writeText(invite).then(
                () => say('Invite copied. Another node joins with it.'),
                () => say('The invite could not be copied. It is on the Network page.'),
              )
            }
            className="mt-1 min-h-control border border-[#5f7d67] font-semibold text-[#e3eee5] hover:bg-forest-750"
          >
            Copy invite
          </button>
        )}
      </div>
    </aside>
  );
}

function SignedOutPage() {
  return (
    <main className="mx-auto flex min-h-screen max-w-xl flex-col justify-center gap-3 p-6">
      <Mark />
      <h1 className="font-display text-2xl font-bold tracking-tight">
        This browser has no access yet
      </h1>
      <p className="text-muted">
        Open the address that <code>kimquy run</code> prints after <code>web</code>. It ends with
        the access token, and this browser keeps a session after that.
      </p>
    </main>
  );
}
