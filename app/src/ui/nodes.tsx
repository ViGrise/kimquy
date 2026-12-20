import { useCallback, useEffect, useRef, useState } from 'react';
import {
  addNode,
  chooseNode,
  chosenNode,
  listNodes,
  type RemoteNode,
  removeNode,
  sentInTheClear,
} from '../api/nodes';
import { Icon } from './icons';
import { ActionButton, Dialog, Field, Note } from './kit';

const THIS_COMPUTER = '__TAURI_INTERNALS__' in window ? 'This computer' : 'This node';

/**
 * Which node the desktop app shows, and a menu to switch to another one or
 * add one: a node on another machine that serves the web interface.
 */
export function NodeSwitcher() {
  const [open, setOpen] = useState(false);
  const [adding, setAdding] = useState(false);
  const [nodes, setNodes] = useState<RemoteNode[]>([]);
  const [error, setError] = useState<string>();
  const menu = useRef<HTMLDivElement>(null);
  const chosen = chosenNode();
  const current = nodes.find((n) => n.url === chosen);

  const reload = useCallback(
    () =>
      listNodes().then(setNodes, (e: unknown) =>
        setError(e instanceof Error ? e.message : String(e)),
      ),
    [],
  );

  useEffect(() => {
    void reload();
  }, [reload]);

  useEffect(() => {
    if (!open) return;
    const outside = (event: MouseEvent) => {
      if (!menu.current?.contains(event.target as Node)) setOpen(false);
    };
    const pressed = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setOpen(false);
    };
    document.addEventListener('mousedown', outside);
    document.addEventListener('keydown', pressed);
    return () => {
      document.removeEventListener('mousedown', outside);
      document.removeEventListener('keydown', pressed);
    };
  }, [open]);

  const item =
    'flex w-full min-h-control items-center gap-2 px-3 text-left text-sm text-[#d7e4d9] hover:bg-forest-850';
  return (
    <div ref={menu} className="relative px-3 max-md:hidden">
      <button
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="flex w-full min-h-control items-center justify-between gap-2 border border-forest-700 px-2.5 text-left text-sm text-[#e3eee5] hover:bg-forest-850"
      >
        <span className="min-w-0 truncate">
          <span className="block text-xs text-[#9eb8a5]">Node</span>
          {chosen ? (current?.name ?? chosen) : THIS_COMPUTER}
        </span>
        <Icon name="chevron" size={14} />
      </button>
      {open && (
        <div
          role="menu"
          className="absolute inset-x-3 top-full z-30 mt-1 border border-forest-700 bg-forest-950 py-1 shadow-lg"
        >
          <button
            type="button"
            role="menuitemradio"
            aria-checked={!chosen}
            onClick={() => chooseNode(null)}
            className={item}
          >
            <span className="w-3.5">{!chosen && <Icon name="tick" size={14} />}</span>
            {THIS_COMPUTER}
          </button>
          {nodes.map((node) => (
            <div key={node.url} className="group flex items-center">
              <button
                type="button"
                role="menuitemradio"
                aria-checked={chosen === node.url}
                onClick={() => chooseNode(node.url)}
                title={node.url}
                className={`${item} min-w-0`}
              >
                <span className="w-3.5 shrink-0">
                  {chosen === node.url && <Icon name="tick" size={14} />}
                </span>
                <span className="truncate">{node.name}</span>
              </button>
              <button
                type="button"
                aria-label={`Remove ${node.name}`}
                onClick={async () => {
                  await removeNode(node.url);
                  if (chosen === node.url) chooseNode(null);
                  else await reload();
                }}
                className="grid size-control shrink-0 place-items-center text-[#9eb8a5] hover:bg-forest-850 hover:text-white"
              >
                <Icon name="close" size={12} />
              </button>
            </div>
          ))}
          <div className="my-1 border-t border-forest-700" />
          <button
            type="button"
            role="menuitem"
            onClick={() => {
              setOpen(false);
              setAdding(true);
            }}
            className={item}
          >
            <span className="w-3.5" />
            Add a node…
          </button>
        </div>
      )}
      {error && <p className="mt-1 text-xs text-[#e8a49f]">{error}</p>}
      {adding && <AddNodeDialog close={() => setAdding(false)} />}
    </div>
  );
}

function AddNodeDialog({ close }: { close: () => void }) {
  const [name, setName] = useState('');
  const [address, setAddress] = useState('');
  const [error, setError] = useState<string>();
  return (
    <Dialog title="Add a node" close={close}>
      <form className="flex flex-col gap-3" onSubmit={(event) => event.preventDefault()}>
        <p className="text-sm text-muted">
          A node on another machine that serves the web interface with <code>web.listen</code>.
          Paste the line <code>kimquy run</code> prints there, with the access token after #.
        </p>
        <Field
          label="Address"
          placeholder="http://192.0.2.5:8433/#…"
          value={address}
          onChange={(e) => setAddress(e.target.value)}
        />
        <Field
          label="Name"
          placeholder="Library server"
          value={name}
          onChange={(e) => setName(e.target.value)}
          note="How the menu names it; the address when left empty"
        />
        {sentInTheClear(address) && (
          <Note tone="warn" title="The token crosses the network unencrypted">
            <span className="text-sm">
              Anyone on the way can read it and control that node. Reach it through an SSH tunnel or
              a proxy with HTTPS instead.
            </span>
          </Note>
        )}
        {error && <Note tone="bad" title={error} />}
        <div className="flex gap-1.5">
          <ActionButton
            look="main"
            disabled={!address.trim()}
            action={async () => {
              setError(undefined);
              try {
                const node = await addNode(name, address);
                chooseNode(node.url);
              } catch (e) {
                setError(e instanceof Error ? e.message : String(e));
              }
            }}
          >
            Add and switch
          </ActionButton>
          <ActionButton action={async () => close()}>Cancel</ActionButton>
        </div>
      </form>
    </Dialog>
  );
}
