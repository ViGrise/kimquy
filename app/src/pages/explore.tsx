import { type FormEvent, useState } from 'react';
import { useLoad } from '../api/context';
import type { Hit } from '../api/types';
import { catalogName, useShared } from '../app';
import { count, license, size } from '../format';
import { FileActions } from '../ui/file';
import { FollowButton } from '../ui/follow';
import { Icon } from '../ui/icons';
import { Button, Empty, Page, Panel, Pill, Problem, Table, td, th } from '../ui/kit';

type Kind = 'catalogs' | 'files';

export function ExplorePage() {
  const [kind, setKind] = useState<Kind>('catalogs');
  const [typed, setTyped] = useState('');
  const [words, setWords] = useState('');
  const submit = (event: FormEvent) => {
    event.preventDefault();
    setWords(typed.trim());
    if (typed.trim()) setKind('files');
  };
  return (
    <Page
      title="Explore"
      note="Search runs on your node. No other node sees what you look for."
      actions={<FollowButton text="Follow by ID" />}
    >
      <Panel>
        <form onSubmit={submit} className="mb-2.5 flex flex-wrap items-center gap-1.5">
          <label className="flex min-h-control flex-[1_1_300px] items-center gap-2 border border-line-strong px-2.5 text-muted focus-within:outline-2 focus-within:outline-[#6bc58a]">
            <Icon name="search" />
            <span className="sr-only">Search</span>
            <input
              type="search"
              value={typed}
              onChange={(e) => {
                setTyped(e.target.value);
                if (!e.target.value) setWords('');
              }}
              placeholder="Titles, authors, text of files you keep whole"
              className="min-w-0 flex-1 appearance-none bg-transparent text-base text-ink outline-none placeholder:text-muted"
            />
          </label>
          <Button type="submit" look="main">
            Search
          </Button>
          <fieldset className="flex">
            <legend className="sr-only">Show</legend>
            {(['catalogs', 'files'] as const).map((value) => (
              <button
                key={value}
                type="button"
                aria-pressed={kind === value}
                onClick={() => setKind(value)}
                className={`min-h-control border px-3 text-sm font-semibold capitalize not-first-of-type:-ml-px ${kind === value ? 'relative border-forest-800 bg-mint-100 text-forest-800' : 'border-line-strong bg-white text-muted hover:bg-mint-100'}`}
              >
                {value}
              </button>
            ))}
          </fieldset>
        </form>
        {kind === 'catalogs' ? <Catalogs words={words} /> : <Files words={words} />}
      </Panel>
    </Page>
  );
}

interface Row {
  id: string;
  name: string;
  about: string;
  entries?: number;
  followed: boolean;
}

function Catalogs({ words }: { words: string }) {
  const { overview } = useShared();
  const listed = useLoad('listed', (c) => c.call('listed', undefined));
  const own: Row[] = overview.catalogs.map((c) => ({
    id: c.id,
    name: catalogName(c, c.id),
    about: c.published
      ? 'Published by this node'
      : c.kind === 'directory'
        ? 'A directory of catalogs'
        : c.kind === 'blocklist'
          ? 'A list of blocked files'
          : c.name
            ? ''
            : 'Waiting for another node to send it',
    entries: c.name ? c.entries : undefined,
    followed: true,
  }));
  const known = new Set(own.map((c) => c.id));
  const others: Row[] = (listed.data ?? [])
    .filter((c) => !known.has(c.id))
    .map((c) => ({
      id: c.id,
      name: c.name,
      about: c.description ?? `Listed by ${c.directory}`,
      followed: false,
    }));
  const wanted = words.toLowerCase();
  const rows = [...own, ...others].filter(
    (row) => !wanted || `${row.name} ${row.about}`.toLowerCase().includes(wanted),
  );
  if (rows.length === 0) {
    return (
      <Empty title={words ? 'No catalog matches' : 'No catalogs yet'}>
        <p className="text-muted">
          {words
            ? 'Try other words, or look for files.'
            : 'Follow a catalog by its ID. Following a directory brings the catalogs it lists here.'}
        </p>
      </Empty>
    );
  }
  return (
    <Table minWidth={620}>
      <thead>
        <tr>
          <th scope="col" className={`${th} w-[60%]`}>
            Catalog
          </th>
          <th scope="col" className={`${th} text-right`}>
            Entries
          </th>
          <th scope="col" className={`${th} text-right`}>
            Follow
          </th>
        </tr>
      </thead>
      <tbody>
        {rows.map((row) => (
          <tr key={row.id}>
            <th scope="row" className={`${td} text-left`}>
              {row.followed ? (
                <a href={`/catalog/${row.id}`} className="font-semibold underline">
                  {row.name}
                </a>
              ) : (
                <span className="font-semibold">{row.name}</span>
              )}
              <span className="block text-sm font-normal text-muted">{row.about}</span>
            </th>
            <td className={`${td} text-right tabular-nums`}>
              {row.entries?.toLocaleString('en') ?? '–'}
            </td>
            <td className={`${td} text-right`}>
              {row.followed ? (
                <Pill tone="good">Following</Pill>
              ) : (
                <FollowButton catalog={row} text="Follow" />
              )}
            </td>
          </tr>
        ))}
      </tbody>
    </Table>
  );
}

function Files({ words }: { words: string }) {
  const { overview } = useShared();
  const found = useLoad<Hit[]>(
    `search ${words}`,
    async (c) => (words ? c.call('search', { text: words }) : []),
    false,
  );
  if (!words) {
    return (
      <Empty title="What are you looking for?">
        <p className="text-muted">
          Type words from a title, an author or a description in the catalogs you follow.
        </p>
      </Empty>
    );
  }
  if (found.error) return <Problem>{found.error.message}</Problem>;
  if (!found.data) return <p className="text-muted">Searching</p>;
  const hits = found.data.filter((hit) => hit.kind === 'file');
  if (hits.length === 0) {
    return (
      <Empty title={`No file matches “${words}”`}>
        <p className="text-muted">Every word has to match. Try fewer, or follow more catalogs.</p>
      </Empty>
    );
  }
  return (
    <>
      <p className="mb-2 text-sm text-muted">
        {count(hits.length, 'file')}, the best matches first
      </p>
      <Table minWidth={720}>
        <thead>
          <tr>
            <th scope="col" className={`${th} w-[44%]`}>
              File
            </th>
            <th scope="col" className={th}>
              License
            </th>
            <th scope="col" className={`${th} text-right`}>
              Size
            </th>
            <th scope="col" className={`${th} text-right`}>
              Read
            </th>
          </tr>
        </thead>
        <tbody>
          {hits.map((hit) => (
            <tr key={`${hit.catalog} ${hit.content}`}>
              <th scope="row" className={`${td} text-left`}>
                <span className="font-semibold wrap-anywhere">{hit.title}</span>
                <a
                  href={`/catalog/${hit.catalog}`}
                  className="block text-sm font-normal text-muted hover:underline"
                >
                  {catalogName(
                    overview.catalogs.find((c) => c.id === hit.catalog),
                    hit.catalog,
                  )}
                </a>
              </th>
              <td className={td}>{license(hit.license)}</td>
              <td className={`${td} text-right whitespace-nowrap tabular-nums`}>
                {size(hit.size)}
              </td>
              <td className={`${td} text-right`}>
                <FileActions content={hit.content} path={hit.path} />
              </td>
            </tr>
          ))}
        </tbody>
      </Table>
    </>
  );
}
