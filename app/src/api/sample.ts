// Made-up answers, for work on the pages without a node.

import type { Client } from './client';
import type { Calls, Catalog, Holder, Option, Status } from './types';

const now = () => Math.floor(Date.now() / 1000);
const id = (n: number) => n.toString(16).padStart(2, '0').repeat(32);

const catalog = (
  n: number,
  name: string,
  entries: number,
  used: number,
  quota: number,
  published = false,
): Catalog => ({
  id: id(n),
  name,
  kind: 'content',
  entries,
  quota: quota * 1e9,
  used: used * 1e9,
  filesHeld: Math.round(entries * 0.6),
  published,
  followed: !published,
});

const catalogs = [
  catalog(1, 'Public Domain Library', 124_820, 62.1, 200),
  catalog(2, 'Open Research Papers', 42_190, 31.6, 100),
  catalog(3, 'Historical Maps Collection', 12_450, 14.2, 50),
  catalog(4, 'Scientific Image Collection', 86_412, 12.9, 100),
  catalog(5, 'World Documentary Archive', 4208, 7.6, 50),
  catalog(6, 'Delta field recordings', 318, 3.1, 0, true),
];
const LIVE = [40, 39, 38, 34, 21, 12];

function status(n: number): Status {
  const live = LIVE[n - 1] ?? 40;
  const giving = live === 34 ? 41 : Math.max(live, live > 36 ? 44 : live);
  const holders: Holder[] = Array.from({ length: giving }, (_, i) => ({
    publicKey: id(100 + i),
    thisNode: i === 0,
    space: 1e11,
    country: null,
    network: null,
    standing: 'proven',
    answered: true,
    provenSince: now() - 86_400 * i,
  }));
  return {
    holders,
    files: catalogs[n - 1]?.entries ?? 0,
    piecesPerGroup: 40,
    belowTarget: live >= 36 ? 0 : live === 34 ? 1204 : 4208,
    needsSource: 0,
    unknown: 0,
    weakest: { content: id(7), path: 'reels/harbour-1.mp4', live, target: 36, needed: 10 },
    listed: [],
  };
}

const option = (name: string, value: Option['value'], origin: Option['origin'] = 'default') => ({
  name,
  value,
  origin,
});

const answers: { [M in keyof Calls]: (params: Calls[M][0]) => Calls[M][1] } = {
  state: () => ({
    node: { state: 'running', external: false },
    store: '/home/library/kimquy/store',
    config: '/home/library/kimquy/kimquy.toml',
    version: 'sample data',
  }),
  overview: () => ({
    publicKey: id(99),
    invite: `kimquy1:${'c2FtcGxl'.repeat(30)}`,
    contacts: 47,
    proven: 61,
    catalogs,
    activity: [
      { time: now() - 120, catalog: id(4), event: 'rebuilt', count: 6, text: null },
      { time: now() - 840, catalog: id(2), event: 'fetched', count: 128, text: null },
      { time: now() - 1560, catalog: id(5), event: 'holdersLost', count: 1, text: null },
      { time: now() - 9000, catalog: id(6), event: 'published', count: 12, text: null },
    ],
  }),
  status: ({ catalog }) => status(Number.parseInt(catalog.slice(0, 2), 16)),
  files: () => ({
    files: [
      ['reels/Harbour life, reel 1.mp4', 'CC-BY-4.0', 1.4e9, 'whole'],
      ['reels/Harbour life, reel 2.mp4', 'CC-BY-4.0', 1.6e9, 'pieces'],
      ['sound/Voices of the delta.flac', 'CC-BY-4.0', 8.2e8, 'no'],
      ['Transcripts, 1962 to 1988.pdf', 'public-domain', 4.6e7, 'whole'],
      ['tools/reel-viewer.zip', 'Apache-2.0', 2.1e6, 'no'],
    ].map(([path, license, bytes, held], i) => ({
      content: id(10 + i),
      path: path as string,
      license: license as string,
      size: bytes as number,
      held: held as 'whole',
      pieces: 4,
    })),
    next: null,
  }),
  listed: () => [
    {
      id: id(21),
      name: 'Global Climate Observation Dataset',
      description: 'Daily station records since 1880',
      languages: ['en'],
      homepage: null,
      directory: 'Open data directory',
      followed: false,
    },
    {
      id: id(22),
      name: 'Open Source Software Archive',
      description: 'Release archives of open source projects',
      languages: ['en'],
      homepage: null,
      directory: 'Open data directory',
      followed: false,
    },
  ],
  search: ({ text }) =>
    ['Harbour life, reel 1', 'Harbour map, 1902'].map((title, i) => ({
      kind: 'file',
      catalog: id(5 - i * 2),
      content: id(10 + i),
      title: `${title} (${text})`,
      path: i ? 'maps/harbour.tif' : 'reels/harbour-1.mp4',
      license: 'CC-BY-4.0',
      mediaType: 'video/mp4',
      size: 1.4e9,
    })),
  options: () => [
    option('network.address', 'public'),
    option('network.public_network', true),
    option('network.relays', ['https://relay.example.org'], 'node'),
    option('network.seeds', [], 'default'),
    option('storage.quota', 0),
    option('storage.pin', 'none'),
    option('sharing.reads', true),
    option('sharing.cache', 10_737_418_240),
    option('healing.enabled', true),
    option('bittorrent.seed', false),
    option('sources.bittorrent.enabled', false),
    option('serve.upload_rate', 0),
  ],
  setOptions: () => ({ restartNeeded: false }),
  follow: () => ({ restartNeeded: false }),
  unfollow: () => ({ restartNeeded: false }),
  createCatalog: () => ({ id: id(8) }),
  publishFile: () => ({ content: id(9) }),
  folders: () => [
    {
      path: '/home/library/publish',
      catalog: id(6),
      error: null,
      published: 318,
      waiting: { total: 0, first: [] },
      pending: { total: 2, first: ['new/reel-9.mp4', 'new/notes.pdf'] },
      left: { total: 0, first: [] },
      skipped: { total: 0, first: [] },
    },
  ],
  addFolder: () => ({ restartNeeded: false }),
  removeFolder: () => ({ restartNeeded: false }),
};

export function sampleClient(): Client {
  return {
    desktop: new URLSearchParams(window.location.search).get('as') !== 'web',
    call: async (method, params) => answers[method](params as never) as never,
    startNode: async () => {},
    openFile: async () => {},
    saveFile: async () => {},
    pick: async (what) => `/home/library/${what}`,
    pickNew: async (name) => `/media/usb/${name}`,
    watch: () => () => {},
  };
}
