import { useState } from 'react';
import { useClient, useLoad } from '../api/context';
import type { OptionValue } from '../api/types';
import { catalogName, useShared } from '../app';
import { count, size } from '../format';
import { FollowButton } from '../ui/follow';
import {
  buttonClass,
  Empty,
  Page,
  Panel,
  PanelTitle,
  Problem,
  Table,
  Toggle,
  td,
  th,
} from '../ui/kit';

/** Colors that tell catalogs apart, also in lightness. */
const COLORS = [
  '#1d4b32',
  '#4b9970',
  '#9ecbaa',
  '#d6a34b',
  '#c96c65',
  '#5a7f9e',
  '#8a6a9e',
  '#93a398',
];

export function StoragePage() {
  const { overview, state } = useShared();
  const catalogs = [...overview.catalogs]
    .filter((c) => c.kind === 'content' || c.quota > 0)
    .sort((a, b) => b.used - a.used);
  const used = catalogs.reduce((sum, c) => sum + c.used, 0);
  const own = catalogs.filter((c) => c.published).reduce((sum, c) => sum + c.used, 0);
  const given = catalogs.reduce((sum, c) => sum + c.quota, 0);
  // Published files take space beside what is given.
  const all = Math.max(used, given + own, 1);
  const free = Math.max(0, given - (used - own));
  return (
    <Page title="Storage" note={`Everything the node holds is in ${state.store}.`}>
      <Panel>
        <div className="mb-2 flex flex-wrap items-baseline justify-between gap-x-5 gap-y-1">
          <h2 className="font-display text-xl font-bold tracking-[-0.3px]">{size(used)} held</h2>
          {given > 0 && (
            <span className="text-muted">
              {size(free)} of the {size(given)} you give is free
            </span>
          )}
        </div>
        {catalogs.length === 0 ? (
          <Empty title="Nothing is held yet">
            <FollowButton look="main" />
          </Empty>
        ) : (
          <>
            <div
              role="img"
              aria-label={`${size(used)} held in ${count(catalogs.length, 'catalog')}`}
              className="mb-2 flex h-4 gap-px overflow-hidden bg-empty"
            >
              {catalogs.map((c, i) => (
                <span
                  key={c.id}
                  style={{
                    width: `${(c.used / all) * 100}%`,
                    background: COLORS[i % COLORS.length],
                  }}
                />
              ))}
            </div>
            <Table minWidth={620}>
              <thead>
                <tr>
                  <th scope="col" className={`${th} w-[44%]`}>
                    Catalog
                  </th>
                  <th scope="col" className={`${th} text-right`}>
                    Held
                  </th>
                  <th scope="col" className={`${th} text-right`}>
                    You give
                  </th>
                  <th scope="col" className={`${th} text-right`}>
                    Space
                  </th>
                </tr>
              </thead>
              <tbody>
                {catalogs.map((c, i) => (
                  <tr key={c.id}>
                    <th scope="row" className={`${td} text-left font-semibold`}>
                      <span
                        className="mr-2 inline-block size-2.5"
                        style={{ background: COLORS[i % COLORS.length] }}
                      />
                      {catalogName(c, c.id)}
                    </th>
                    <td className={`${td} text-right whitespace-nowrap tabular-nums`}>
                      {size(c.used)}
                    </td>
                    <td className={`${td} text-right whitespace-nowrap`}>
                      {c.published && !c.followed ? 'Your own files' : size(c.quota)}
                    </td>
                    <td className={`${td} text-right`}>
                      <a href={`/catalog/${c.id}`} className={buttonClass()}>
                        {c.followed ? 'Change' : 'Open'}
                      </a>
                    </td>
                  </tr>
                ))}
              </tbody>
            </Table>
          </>
        )}
      </Panel>
      <Sharing />
    </Page>
  );
}

function Sharing() {
  const client = useClient();
  const { change } = useShared();
  const options = useLoad('options', (c) => c.call('options', {}));
  const [error, setError] = useState<string>();
  const value = (name: string) => options.data?.find((o) => o.name === name)?.value;
  const set = (next: Record<string, OptionValue>, done: string) => {
    setError(undefined);
    change(() => client.call('setOptions', { options: next }), done)
      .then(options.reload)
      .catch((e: Error) => setError(e.message));
  };
  if (!options.data) return null;
  const cache = value('sharing.cache');
  return (
    <Panel>
      <PanelTitle>Sharing</PanelTitle>
      <Toggle
        label="Share files you read"
        note={`Uses up to ${size(typeof cache === 'number' ? cache : 0)}. Others can see which files.`}
        on={value('sharing.reads') === true}
        change={(on) =>
          set(
            { 'sharing.reads': on },
            on ? 'Files you read are shared.' : 'Your reads stay private.',
          )
        }
      />
      <Toggle
        label="Rebuild lost pieces"
        note="Puts back pieces whose holders went away"
        on={value('healing.enabled') === true}
        change={(on) =>
          set(
            { 'healing.enabled': on },
            on ? 'The node rebuilds lost pieces.' : 'The node leaves rebuilding to others.',
          )
        }
      />
      <Toggle
        label="Use BitTorrent"
        note="Reads from swarms and seeds what you hold. A swarm shows this computer’s IP address to everyone in it."
        on={value('bittorrent.seed') === true && value('sources.bittorrent.enabled') === true}
        change={(on) =>
          set(
            { 'bittorrent.seed': on, 'sources.bittorrent.enabled': on },
            on ? 'The node joins swarms.' : 'The node leaves every swarm.',
          )
        }
      />
      {error && <Problem>{error}</Problem>}
    </Panel>
  );
}
