import { useState } from 'react';
import { useClient, useLoad } from '../api/context';
import type { Catalog, OptionValue, StoredFile } from '../api/types';
import { catalogName, useShared } from '../app';
import { count, license, size } from '../format';
import { navigate } from '../route';
import { FileActions } from '../ui/file';
import {
  ActionButton,
  Button,
  Dialog,
  Page,
  Panel,
  PanelTitle,
  Problem,
  Table,
  Toggle,
  td,
  th,
} from '../ui/kit';
import { health, PieceGrid } from '../ui/pieces';
import { nearestStop, SpaceSlider } from '../ui/space';

export function CatalogPage({ id }: { id: string }) {
  const { overview, say } = useShared();
  const catalog = overview.catalogs.find((c) => c.id === id);
  const [leaving, setLeaving] = useState(false);
  const back = { href: '/explore', text: 'Explore' };
  if (!catalog) {
    return (
      <Page title="Not followed" back={back}>
        <p className="text-muted">This node does not follow the catalog {id}.</p>
      </Page>
    );
  }
  return (
    <Page
      title={catalogName(catalog, id)}
      back={back}
      note={catalog.published ? 'Published and signed by this node' : 'Signed by its publisher'}
      actions={
        <>
          <Button
            onClick={() =>
              navigator.clipboard
                .writeText(id)
                .then(() => say('Catalog ID copied. Others follow the catalog with it.'))
            }
          >
            Copy catalog ID
          </Button>
          {catalog.followed && <Button onClick={() => setLeaving(true)}>Stop following</Button>}
        </>
      }
    >
      <div className="flex flex-wrap gap-2.5">
        <LivePieces catalog={catalog} />
        {catalog.followed && <YourPart key={`${catalog.quota}`} catalog={catalog} />}
      </div>
      {catalog.kind === 'content' && <Files catalog={catalog} />}
      {leaving && <LeaveDialog catalog={catalog} close={() => setLeaving(false)} />}
    </Page>
  );
}

function LivePieces({ catalog }: { catalog: Catalog }) {
  const { statuses, checkStatus } = useShared();
  const status = statuses[catalog.id];
  const weakest = status?.weakest;
  let title = 'Asking its holders';
  let text = 'Each holder says which pieces it has. This can take a minute.';
  if (catalog.kind !== 'content') {
    title = catalog.kind ? count(catalog.entries, 'entry', 'entries') : 'Waiting for the catalog';
    text = catalog.kind
      ? 'This catalog lists other catalogs or blocked files, so it has no pieces to hold.'
      : 'No node that has it answered yet. Your node asks again every few minutes.';
  } else if (status && !weakest) {
    title = 'No files yet';
    text = 'Pieces appear here once the catalog lists a file.';
  } else if (status && weakest) {
    const spare = weakest.live - weakest.needed;
    title = `${weakest.live} of ${status.piecesPerGroup} pieces are live`;
    text =
      spare < 0
        ? `The weakest file needs ${weakest.needed} pieces to be rebuilt, so it has to come from a returning holder or another source.`
        : spare === 0
          ? `Exactly enough to rebuild the weakest file. Losing one more would end it.`
          : `This is the weakest file. Any ${weakest.needed} pieces rebuild it, so it survives losing ${spare} more.`;
  }
  const missing = status ? health(status).missing : 0;
  return (
    <section className="flex min-w-0 flex-[3_1_460px] flex-col gap-3 bg-forest-900 p-4 text-[#e3eee5]">
      <div>
        <h2 className="font-display text-xl leading-tight font-bold tracking-[-0.3px] text-white">
          {title}
        </h2>
        <p className="mt-1 max-w-[60ch]">{text}</p>
      </div>
      {status && weakest && (
        <>
          <PieceGrid live={weakest.live} all={status.piecesPerGroup} />
          <p className="text-sm text-[#c1d6c7]">
            Each square is a piece on a different machine.
            {missing > 0 &&
              ` ${count(missing, 'more holder')} would give every piece a machine of its own.`}
            {status.belowTarget > 0 &&
              ` ${count(status.belowTarget, 'file')} of ${status.files.toLocaleString('en')} ${status.belowTarget === 1 ? 'is' : 'are'} below the number to keep.`}
          </p>
        </>
      )}
      {catalog.kind === 'content' && status && (
        <div>
          <ActionButton action={() => checkStatus(catalog.id)}>Ask again</ActionButton>
        </div>
      )}
    </section>
  );
}

function YourPart({ catalog }: { catalog: Catalog }) {
  const client = useClient();
  const { change } = useShared();
  const options = useLoad(`options ${catalog.id}`, (c) =>
    c.call('options', { catalog: catalog.id }),
  );
  const [space, setSpace] = useState(catalog.quota);
  const value = (name: string) => options.data?.find((o) => o.name === name)?.value;
  const set = (name: string, next: OptionValue, done: string) =>
    change(
      () => client.call('setOptions', { catalog: catalog.id, options: { [name]: next } }),
      done,
    ).then(options.reload);
  const [error, setError] = useState<string>();
  const toggle = (name: string, next: OptionValue, done: string) => {
    setError(undefined);
    set(name, next, done).catch((e: Error) => setError(e.message));
  };
  return (
    <Panel className="flex-[2_1_320px]">
      <PanelTitle note={`This node holds ${size(catalog.used)} of this catalog`}>
        Your part
      </PanelTitle>
      <SpaceSlider bytes={space} change={setSpace} />
      {nearestStop(space) !== nearestStop(catalog.quota) && (
        <div className="mb-2 flex flex-col gap-2">
          {space < catalog.used && (
            <p className="text-sm text-warn-ink">
              The node keeps what it holds until others have it, and takes nothing more.
            </p>
          )}
          <div>
            <ActionButton
              look="main"
              action={() => set('storage.quota', space, `You give ${size(space)}.`)}
            >
              Save
            </ActionButton>
          </div>
        </div>
      )}
      <Toggle
        label="Keep every file whole"
        note="As ordinary files you can read offline, within the space you give"
        on={value('storage.pin') === 'full'}
        change={(on) =>
          toggle('storage.pin', on ? 'full' : 'none', on ? 'Files are kept whole.' : 'Pieces only.')
        }
      />
      <Toggle
        label="Share files you read"
        note="Others can fetch them from you, and see which"
        on={value('sharing.reads') === true}
        change={(on) =>
          toggle(
            'sharing.reads',
            on,
            on ? 'Files you read are shared.' : 'Your reads stay private.',
          )
        }
      />
      {error && <Problem>{error}</Problem>}
    </Panel>
  );
}

const HELD: Record<StoredFile['held'], string> = {
  whole: 'On this computer',
  pieces: 'Pieces here, rest from the network',
  no: 'From the network',
};

function Files({ catalog }: { catalog: Catalog }) {
  const client = useClient();
  const first = useLoad(`files ${catalog.id}`, (c) => c.call('files', { catalog: catalog.id }));
  // Pages after the first, and the first file they were loaded after.
  const [more, setMore] = useState<{ from: string; files: StoredFile[]; next: string | null }>();
  if (first.error) return <Problem>{first.error.message}</Problem>;
  if (!first.data) return null;
  const later = more?.from === first.data.next ? more : undefined;
  const files = [...first.data.files, ...(later?.files ?? [])];
  const next = later ? later.next : first.data.next;
  return (
    <Panel>
      <PanelTitle note={count(catalog.entries, 'file')}>Files</PanelTitle>
      {files.length === 0 ? (
        <p className="text-muted">The catalog lists no file yet.</p>
      ) : (
        <Table minWidth={760}>
          <thead>
            <tr>
              <th scope="col" className={`${th} w-[38%]`}>
                File
              </th>
              <th scope="col" className={th}>
                License
              </th>
              <th scope="col" className={`${th} text-right`}>
                Size
              </th>
              <th scope="col" className={th}>
                Where
              </th>
              <th scope="col" className={`${th} text-right`}>
                Read
              </th>
            </tr>
          </thead>
          <tbody>
            {files.map((file) => (
              <tr key={file.content}>
                <th scope="row" className={`${td} text-left font-semibold wrap-anywhere`}>
                  {file.path}
                </th>
                <td className={td}>{license(file.license)}</td>
                <td className={`${td} text-right whitespace-nowrap tabular-nums`}>
                  {size(file.size)}
                </td>
                <td className={`${td} text-muted`}>{HELD[file.held]}</td>
                <td className={`${td} text-right`}>
                  <FileActions content={file.content} path={file.path} />
                </td>
              </tr>
            ))}
          </tbody>
        </Table>
      )}
      {next && (
        <div className="mt-3">
          <ActionButton
            action={async () => {
              const page = await client.call('files', { catalog: catalog.id, after: next });
              setMore({
                from: later?.from ?? next,
                files: [...(later?.files ?? []), ...page.files],
                next: page.next,
              });
            }}
          >
            Show more
          </ActionButton>
        </div>
      )}
    </Panel>
  );
}

function LeaveDialog({ catalog, close }: { catalog: Catalog; close: () => void }) {
  const client = useClient();
  const { change } = useShared();
  return (
    <Dialog title={`Stop following ${catalogName(catalog, catalog.id)}?`} close={close}>
      <p className="mb-4">
        The node stops updating the catalog and holding new pieces for it. Others lose the{' '}
        {size(catalog.quota)} you give.
      </p>
      <div className="flex justify-end gap-2">
        <Button onClick={close}>Keep following</Button>
        <ActionButton
          look="danger"
          action={async () => {
            await change(
              () => client.call('unfollow', { catalog: catalog.id }),
              'You no longer follow the catalog.',
            );
            navigate('/explore');
          }}
        >
          Stop following
        </ActionButton>
      </div>
    </Dialog>
  );
}
