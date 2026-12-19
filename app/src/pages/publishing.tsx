import { useState } from 'react';
import { useClient, useLoad } from '../api/context';
import type { Catalog, Folder, Names } from '../api/types';
import { catalogName, useShared } from '../app';
import { count } from '../format';
import {
  ActionButton,
  Button,
  Choice,
  Dialog,
  Empty,
  Field,
  Note,
  Page,
  Panel,
  PanelTitle,
  Problem,
} from '../ui/kit';

const LICENSES: [string, string][] = [
  ['CC0-1.0', 'CC0, no rights reserved'],
  ['CC-BY-4.0', 'CC BY 4.0, credit'],
  ['CC-BY-SA-4.0', 'CC BY-SA 4.0, credit and share alike'],
  ['CC-BY-NC-4.0', 'CC BY-NC 4.0, credit, no commerce'],
  ['public-domain', 'Public domain'],
  ['Apache-2.0', 'Apache 2.0'],
  ['MIT', 'MIT'],
  ['LicenseRef-own-work', 'My own work, no open license yet'],
];

type Open = 'catalog' | 'file' | 'folder' | undefined;

export function PublishingPage() {
  const { overview } = useShared();
  const mine = overview.catalogs.filter((c) => c.published && c.kind === 'content');
  const [open, setOpen] = useState<Open>();
  const close = () => setOpen(undefined);
  return (
    <Page
      title="Publishing"
      note="What you publish is signed by this node and stays available to everyone who follows it."
      actions={
        mine.length > 0 && (
          <>
            <Button onClick={() => setOpen('catalog')}>Create a catalog</Button>
            <Button look="main" onClick={() => setOpen('file')}>
              Publish a file
            </Button>
          </>
        )
      }
    >
      {mine.length === 0 ? (
        <Panel>
          <Empty title="Create a catalog first">
            <p className="max-w-prose text-muted">
              A catalog is a signed list of files with their licenses. Others follow it to read and
              to help keep what is in it.
            </p>
            <Button look="main" onClick={() => setOpen('catalog')}>
              Create a catalog
            </Button>
          </Empty>
        </Panel>
      ) : (
        <>
          <Panel>
            <PanelTitle>Your catalogs</PanelTitle>
            <ul>
              {mine.map((catalog) => (
                <li
                  key={catalog.id}
                  className="flex items-center justify-between gap-4 border-b border-line-soft py-1.5 last:border-0"
                >
                  <a href={`/catalog/${catalog.id}`} className="font-semibold underline">
                    {catalogName(catalog, catalog.id)}
                  </a>
                  <span className="text-muted">{count(catalog.entries, 'file')}</span>
                </li>
              ))}
            </ul>
          </Panel>
          <Folders catalogs={overview.catalogs} add={() => setOpen('folder')} />
        </>
      )}
      {open === 'catalog' && <CatalogDialog close={close} />}
      {open === 'file' && <FileDialog catalogs={mine} close={close} />}
      {open === 'folder' && <FolderDialog catalogs={mine} close={close} />}
    </Page>
  );
}

function Folders({ catalogs, add }: { catalogs: Catalog[]; add: () => void }) {
  const client = useClient();
  const { change } = useShared();
  const folders = useLoad('folders', (c) => c.call('folders', undefined));
  return (
    <Panel>
      <div className="flex flex-wrap items-start justify-between gap-3">
        <PanelTitle note="Every file you put in one is published. The files stay where they are.">
          Publish folders
        </PanelTitle>
        <Button onClick={add}>Add a folder</Button>
      </div>
      {folders.error && <Problem>{folders.error.message}</Problem>}
      {folders.data?.length === 0 && <p className="text-muted">No folder is published.</p>}
      <div className="flex flex-col gap-3">
        {folders.data?.map((folder) => (
          <article key={folder.path} className="flex flex-col gap-2">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="min-w-0">
                <h3 className="font-semibold break-all">{folder.path}</h3>
                <p className="text-sm text-muted">
                  {count(folder.published, 'file')} in{' '}
                  {catalogName(
                    catalogs.find((c) => c.id === folder.catalog),
                    folder.catalog,
                  )}
                </p>
              </div>
              <ActionButton
                action={() =>
                  change(
                    () => client.call('removeFolder', { path: folder.path }),
                    'The folder is no longer watched. What it published stays.',
                  ).then(folders.reload)
                }
              >
                Stop publishing
              </ActionButton>
            </div>
            <FolderNotes folder={folder} />
          </article>
        ))}
      </div>
    </Panel>
  );
}

function FolderNotes({ folder }: { folder: Folder }) {
  if (folder.error) return <Note tone="bad" title={folder.error} />;
  const names = ({ first, total }: Names) =>
    first.slice(0, 5).join(', ') + (total > 5 ? ` and ${total - 5} more` : '');
  return (
    <>
      {folder.pending.total > 0 && (
        <Note
          tone="warn"
          title={`${count(folder.pending.total, 'file')} ${folder.pending.total === 1 ? 'waits' : 'wait'} for a license`}
        >
          <p className="wrap-anywhere">
            {names(folder.pending)}. Put a file such as <code>name.pdf.kimquy.toml</code> with a{' '}
            <code>license</code> line beside each.
          </p>
        </Note>
      )}
      {folder.skipped.total > 0 && (
        <Note tone="warn" title={`${count(folder.skipped.total, 'file')} left out`}>
          <p className="wrap-anywhere">{names(folder.skipped)}</p>
        </Note>
      )}
      {folder.waiting.total > 0 && (
        <p className="text-sm text-muted">
          {count(folder.waiting.total, 'new file')} will be published in a moment.
        </p>
      )}
    </>
  );
}

/** A path on the node's machine: picked in the app, typed in a browser. */
function PathField({
  label,
  kind,
  value,
  change,
  name = '',
}: {
  label: string;
  kind: 'file' | 'folder' | 'new';
  value: string;
  change: (path: string) => void;
  name?: string;
}) {
  const client = useClient();
  if (!client.desktop) {
    return (
      <Field
        label={label}
        placeholder="/full/path"
        value={value}
        onChange={(e) => change(e.target.value)}
        note="A path on the node’s machine"
      />
    );
  }
  return (
    <div className="flex items-end gap-2">
      <Field label={label} value={value} readOnly placeholder="None chosen" />
      <Button
        onClick={async () => {
          const path = await (kind === 'new' ? client.pickNew(name) : client.pick(kind));
          if (path) change(path);
        }}
      >
        Choose
      </Button>
    </div>
  );
}

function CatalogDialog({ close }: { close: () => void }) {
  const client = useClient();
  const { change } = useShared();
  const [name, setName] = useState('');
  const [contact, setContact] = useState('');
  const [key, setKey] = useState('');
  return (
    <Dialog title="Create a catalog" close={close}>
      <div className="flex flex-col gap-3">
        <Field label="Name" value={name} onChange={(e) => setName(e.target.value)} />
        <Field
          label="Contact for complaints"
          type="email"
          value={contact}
          onChange={(e) => setContact(e.target.value)}
          note="Everyone who follows the catalog sees this address."
        />
        <PathField
          label="Where to write the recovery key"
          kind="new"
          name={`${name || 'catalog'} recovery.key`}
          value={key}
          change={setKey}
        />
        <p className="text-sm text-muted">
          The recovery key takes the catalog back if this computer is lost or stolen. Keep it on a
          USB stick or on paper, away from this computer.
        </p>
        <div className="flex justify-end">
          <ActionButton
            look="main"
            disabled={!name.trim() || !contact.trim() || !key.trim()}
            action={async () => {
              await change(async () => {
                await client.call('createCatalog', {
                  name: name.trim(),
                  contact: contact.trim(),
                  recoveryOut: key.trim(),
                });
                return { restartNeeded: false };
              }, 'Catalog created. Move its recovery key somewhere safe.');
              close();
            }}
          >
            Create
          </ActionButton>
        </div>
      </div>
    </Dialog>
  );
}

const CatalogChoice = (props: {
  catalogs: Catalog[];
  value: string;
  change: (id: string) => void;
}) => (
  <Choice
    label="Catalog"
    value={props.value}
    options={props.catalogs.map((c) => [c.id, catalogName(c, c.id)])}
    change={props.change}
  />
);

function FileDialog({ catalogs, close }: { catalogs: Catalog[]; close: () => void }) {
  const client = useClient();
  const { change } = useShared();
  const [catalog, setCatalog] = useState(catalogs[0]?.id ?? '');
  const [file, setFile] = useState('');
  const [title, setTitle] = useState('');
  const [license, setLicense] = useState('CC-BY-4.0');
  const [credit, setCredit] = useState('');
  const [basis, setBasis] = useState('');
  const [where, setWhere] = useState('');
  const free = license === 'public-domain';
  const ready = file.trim() && (!free || (basis.trim() && where.trim()));
  return (
    <Dialog title="Publish a file" close={close}>
      <div className="flex flex-col gap-3">
        <PathField label="File" kind="file" value={file} change={setFile} />
        {catalogs.length > 1 && (
          <CatalogChoice catalogs={catalogs} value={catalog} change={setCatalog} />
        )}
        <Field
          label="Title"
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          note="The file name when left empty"
        />
        <Choice label="License" value={license} options={LICENSES} change={setLicense} />
        {free ? (
          <>
            <Field
              label="Why it is in the public domain"
              placeholder="Author died in 1940"
              value={basis}
              onChange={(e) => setBasis(e.target.value)}
            />
            <Field
              label="In which countries"
              placeholder="US, VN, or * for everywhere"
              value={where}
              onChange={(e) => setWhere(e.target.value)}
            />
          </>
        ) : (
          <Field
            label="Credit"
            value={credit}
            onChange={(e) => setCredit(e.target.value)}
            note="Names the license asks to show"
          />
        )}
        {license === 'LicenseRef-own-work' && (
          <p className="text-sm text-warn-ink">
            Other nodes keep copies only under an open license, so this file depends on your
            computer.
          </p>
        )}
        <div className="flex items-center justify-between gap-4">
          <p className="text-sm text-muted">
            Publish only what you may share. Others can keep copies.
          </p>
          <ActionButton
            look="main"
            disabled={!ready}
            action={async () => {
              await change(async () => {
                await client.call('publishFile', {
                  catalog,
                  file: file.trim(),
                  title: title.trim() || undefined,
                  license,
                  basis: free ? basis.trim() : undefined,
                  jurisdictions: free
                    ? where
                        .split(/[\s,]+/)
                        .filter(Boolean)
                        .map((code) => code.toUpperCase())
                    : undefined,
                  attribution: credit.trim() || undefined,
                });
                return { restartNeeded: false };
              }, 'Published.');
              close();
            }}
          >
            Publish
          </ActionButton>
        </div>
      </div>
    </Dialog>
  );
}

function FolderDialog({ catalogs, close }: { catalogs: Catalog[]; close: () => void }) {
  const client = useClient();
  const { change } = useShared();
  const [catalog, setCatalog] = useState(catalogs[0]?.id ?? '');
  const [path, setPath] = useState('');
  const [license, setLicense] = useState('');
  return (
    <Dialog title="Add a publish folder" close={close}>
      <div className="flex flex-col gap-3">
        <PathField label="Folder" kind="folder" value={path} change={setPath} />
        {catalogs.length > 1 && (
          <CatalogChoice catalogs={catalogs} value={catalog} change={setCatalog} />
        )}
        <Choice
          label="License of its files"
          value={license}
          options={[
            ['', 'None, files wait until each has one'],
            // A public-domain claim needs its reasons for each file.
            ...LICENSES.filter(([id]) => id !== 'public-domain'),
          ]}
          change={setLicense}
        />
        <p className="text-sm text-muted">
          {license
            ? 'Every file in the folder is published, also the ones you add later.'
            : 'Nothing is published until a file has a license beside it.'}
        </p>
        <div className="flex justify-end">
          <ActionButton
            look="main"
            disabled={!path.trim()}
            action={async () => {
              await change(
                () =>
                  client.call('addFolder', {
                    path: path.trim(),
                    catalog,
                    license: license || undefined,
                  }),
                'The node watches the folder.',
              );
              close();
            }}
          >
            Add the folder
          </ActionButton>
        </div>
      </div>
    </Dialog>
  );
}
