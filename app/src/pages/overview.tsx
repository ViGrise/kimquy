import type { Activity, Catalog } from '../api/types';
import { catalogName, useShared } from '../app';
import { ago, count, size } from '../format';
import { FollowButton } from '../ui/follow';
import {
  buttonClass,
  Empty,
  Note,
  Page,
  Panel,
  PanelTitle,
  Pill,
  Table,
  type Tone,
  td,
  th,
} from '../ui/kit';
import { health, PieceBar } from '../ui/pieces';
import { JoinForm } from './network';

function Metric({ name, value, note }: { name: string; value: string; note: string }) {
  return (
    <div className="flex min-w-0 flex-col bg-white px-3.5 py-2.5">
      <dt className="text-sm text-muted">{name}</dt>
      <dd className="flex flex-wrap items-baseline gap-x-2">
        <strong className="font-display text-2xl leading-tight font-bold tracking-[-0.4px] tabular-nums">
          {value}
        </strong>
        <span className="text-sm text-muted">{note}</span>
      </dd>
    </div>
  );
}

export function OverviewPage() {
  const { overview, statuses, state } = useShared();
  const content = overview.catalogs.filter((c) => c.kind !== 'directory' && c.kind !== 'blocklist');
  const held = overview.catalogs.reduce((sum, c) => sum + c.used, 0);
  const given = overview.catalogs.reduce((sum, c) => sum + c.quota, 0);
  const files = overview.catalogs.reduce((sum, c) => sum + c.filesHeld, 0);
  const known = content.flatMap((c) => statuses[c.id] ?? []);
  const below = known.reduce((sum, s) => sum + s.belowTarget, 0);
  const external = state.node.state === 'running' && state.node.external;

  if (overview.catalogs.length === 0) return <FirstSteps />;
  return (
    <Page
      title="Overview"
      note={`Your node helps preserve ${count(content.length, 'catalog')}.${external ? ' It runs in another program on this computer.' : ''}`}
      actions={
        <>
          <FollowButton />
          <a href="/publishing" className={buttonClass('main')}>
            Publish files
          </a>
        </>
      }
    >
      <dl className="grid shrink-0 grid-cols-4 gap-px border border-line bg-line max-lg:grid-cols-2">
        <Metric
          name="Storage held"
          value={size(held)}
          note={given > 0 ? `of the ${size(given)} you give` : 'your own files'}
        />
        <Metric name="Files held" value={files.toLocaleString('en')} note="whole or in pieces" />
        <Metric
          name="Proven holders"
          value={overview.proven.toLocaleString('en')}
          note="passed this node’s audits"
        />
        <Metric
          name="Files below target"
          value={known.length ? below.toLocaleString('en') : '–'}
          note={known.length < content.length ? 'still checking' : 'with too few live pieces'}
        />
      </dl>
      <div className="flex flex-wrap gap-2.5">
        <Panel className="flex-[3_1_440px]">
          <PanelTitle note="Live pieces of the weakest file. The line marks how many to keep.">
            Catalog health
          </PanelTitle>
          <div className="flex flex-col gap-3">
            {content.map((catalog) => (
              <CatalogHealth key={catalog.id} catalog={catalog} />
            ))}
          </div>
        </Panel>
        <Attention catalogs={content} />
      </div>
      <Panel>
        <PanelTitle>Recent activity</PanelTitle>
        {overview.activity.length === 0 ? (
          <p className="text-muted">Nothing happened since the node started.</p>
        ) : (
          <Table minWidth={560}>
            <thead>
              <tr>
                <th scope="col" className={`${th} w-[46%]`}>
                  Event
                </th>
                <th scope="col" className={`${th} w-[34%]`}>
                  Catalog
                </th>
                <th scope="col" className={th}>
                  When
                </th>
              </tr>
            </thead>
            <tbody>
              {overview.activity.slice(0, 12).map((activity, i) => (
                <ActivityRow
                  // Two events may share a time and a catalog.
                  // biome-ignore lint/suspicious/noArrayIndexKey: rows have no identity
                  key={`${activity.time} ${i}`}
                  activity={activity}
                  catalog={overview.catalogs.find((c) => c.id === activity.catalog)}
                />
              ))}
            </tbody>
          </Table>
        )}
      </Panel>
    </Page>
  );
}

function CatalogHealth({ catalog }: { catalog: Catalog }) {
  const status = useShared().statuses[catalog.id];
  const state = status && health(status);
  return (
    <a href={`/catalog/${catalog.id}`} className="flex flex-col gap-1">
      <span className="flex items-center justify-between gap-3">
        <strong className="min-w-0 truncate font-semibold">
          {catalogName(catalog, catalog.id)}
        </strong>
        <span className="flex items-center gap-3">
          {status?.weakest && (
            <span className="text-sm whitespace-nowrap text-muted">
              {status.weakest.live} of {status.piecesPerGroup}
            </span>
          )}
          <Pill tone={state?.tone ?? 'quiet'}>{state?.text ?? 'Checking'}</Pill>
        </span>
      </span>
      {status && state && <PieceBar status={status} tone={state.tone} />}
    </a>
  );
}

function Attention({ catalogs }: { catalogs: Catalog[] }) {
  const { statuses } = useShared();
  const notes = catalogs.flatMap((catalog) => {
    const status = statuses[catalog.id];
    if (!status?.weakest) return [];
    const { weakest, piecesPerGroup } = status;
    const { tone, missing } = health(status);
    if (tone === 'good' || tone === 'quiet') return [];
    const name = catalogName(catalog, catalog.id);
    const lost = weakest.live < weakest.needed;
    const title = lost
      ? `${name}: ${count(status.needsSource, 'file')} cannot be rebuilt from the network`
      : missing > 0
        ? `${name} has ${piecesPerGroup - missing} of ${piecesPerGroup} holders`
        : `${name}: ${count(status.belowTarget, 'file')} being rebuilt`;
    const text = lost
      ? 'They come back when a holder returns, or from a source their publisher named.'
      : missing > 0
        ? catalog.published
          ? 'Share the catalog ID or this node’s invite, so others can give it space.'
          : `Files still rebuild from any ${weakest.needed} pieces. Give it more space, or tell others about it.`
        : 'Holders are restoring the pieces they lost. Nothing to do.';
    return [
      { id: catalog.id, tone: tone as 'warn' | 'bad', title, text, act: lost || missing > 0 },
    ];
  });
  return (
    <Panel className="flex-[2_1_320px]">
      <PanelTitle>Needs attention</PanelTitle>
      <div className="flex flex-col gap-2">
        {notes.length === 0 && (
          <p className="text-muted">Nothing. Every catalog checked is healthy.</p>
        )}
        {notes.map((note) => (
          <Note key={note.id} tone={note.tone} title={note.title}>
            <p>{note.text}</p>
            {note.act && (
              <div>
                <a href={`/catalog/${note.id}`} className={buttonClass()}>
                  Open the catalog
                </a>
              </div>
            )}
          </Note>
        ))}
      </div>
    </Panel>
  );
}

function describe({ event, count: n, text }: Activity): [text: string, tone: Tone] {
  const some = n ?? 0;
  switch (event) {
    case 'fetched':
      return [`Took ${count(some, 'piece')} to hold`, 'good'];
    case 'rebuilt':
      return [`Rebuilt ${count(some, 'piece')}`, 'good'];
    case 'released':
      return [`Let go of ${count(some, 'removed file')}`, 'quiet'];
    case 'published':
      return [`Published ${count(some, 'file')}`, 'good'];
    case 'holdersLost':
      return [`${count(some, 'holder')} failed the audits`, 'bad'];
    case 'trouble':
      return [text ?? 'Something went wrong', 'warn'];
    case 'recovered':
      return ['Works again', 'good'];
  }
}

const DOTS: Record<Tone, string> = {
  good: 'bg-forest-500',
  warn: 'bg-warn',
  bad: 'bg-bad',
  quiet: 'bg-muted',
};

function ActivityRow({ activity, catalog }: { activity: Activity; catalog: Catalog | undefined }) {
  const [text, tone] = describe(activity);
  return (
    <tr>
      <th scope="row" className={`${td} text-left font-semibold`}>
        <span className="flex items-baseline gap-2.5">
          <span className={`size-2 shrink-0 ${DOTS[tone]}`} />
          <span className="wrap-anywhere">{text}</span>
        </span>
      </th>
      <td className={td}>{catalogName(catalog, activity.catalog)}</td>
      <td className={`${td} whitespace-nowrap text-muted`}>{ago(activity.time)}</td>
    </tr>
  );
}

function FirstSteps() {
  const { overview } = useShared();
  return (
    <Page title="Welcome to Kimquy" note="Your node runs. Two steps put it to work.">
      <div className="flex flex-wrap items-start gap-2.5">
        <Panel className="flex-[1_1_380px]">
          <PanelTitle note="Someone who runs a node gives you its invite.">
            {overview.contacts > 0 ? 'You are on a network' : 'Join a network'}
          </PanelTitle>
          {overview.contacts > 0 ? (
            <p>
              This node knows {count(overview.contacts, 'other node')}. You can add more invites on
              the{' '}
              <a href="/network" className="font-semibold text-forest-600 underline">
                Network
              </a>{' '}
              page.
            </p>
          ) : (
            <JoinForm />
          )}
        </Panel>
        <Panel className="flex-[1_1_380px]">
          <Empty title="Follow a catalog, or publish your own">
            <p className="text-muted">
              A catalog lists files with their licenses. Following one lets you search and read it,
              and the space you give it helps keep it.
            </p>
            <div className="flex flex-wrap gap-2">
              <FollowButton look="main" />
              <a href="/publishing" className={buttonClass()}>
                Create a catalog
              </a>
            </div>
          </Empty>
        </Panel>
      </div>
    </Page>
  );
}
