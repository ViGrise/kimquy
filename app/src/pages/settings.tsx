import { type KeyboardEvent, useEffect, useId, useState } from 'react';
import { useClient, useLoad } from '../api/context';
import type { Option, OptionKind, OptionValue } from '../api/types';
import { useShared } from '../app';
import { ActionButton, Field, Note, Page, Panel, Pill, Switch } from '../ui/kit';

/** The groups of options, in the order of the configuration file. */
const GROUPS: Record<string, string> = {
  network: 'Network',
  storage: 'Storage',
  licenses: 'Licenses',
  sharing: 'Sharing',
  serve: 'Serving',
  web: 'Web interface',
  audits: 'Audits',
  healing: 'Healing',
  blocklist: 'Blocklist',
  reputation: 'Reputation',
  search: 'Search',
  cache: 'Cache',
  ip_data: 'IP data',
  bittorrent: 'BitTorrent',
  sources: 'Sources',
};

const groupOf = (name: string) => name.split('.')[0] ?? '';
const title = (group: string) => GROUPS[group] ?? group;

const BINARY = [
  ['TiB', 2 ** 40],
  ['GiB', 2 ** 30],
  ['MiB', 2 ** 20],
  ['KiB', 2 ** 10],
] as const;

/** A size in the largest binary unit it is a whole number of, as the node writes it. */
function writtenSize(bytes: number): string {
  for (const [unit, scale] of BINARY) {
    if (bytes >= scale && bytes % scale === 0) return `${bytes / scale} ${unit}`;
  }
  return String(bytes);
}

/** An option's value as it is written in its field. */
export function written(value: OptionValue, kind: OptionKind): string {
  if (value === null) return '';
  if (Array.isArray(value)) return value.join('\n');
  if (kind === 'size' && typeof value === 'number') return writtenSize(value);
  return String(value);
}

/** What the person wrote, as a value of the option's kind. */
export function readValue(text: string, kind: OptionKind): OptionValue {
  const trimmed = text.trim();
  if (kind === 'list') return trimmed ? trimmed.split(/\s*[\n,]\s*/).filter(Boolean) : [];
  if (trimmed === '') return null;
  if ((kind === 'count' || kind === 'seconds' || kind === 'size') && /^\d+$/.test(trimmed)) {
    return Number(trimmed);
  }
  if (kind === 'flag') return trimmed === 'true';
  return trimmed;
}

/** The default of an option, as the helper text names it. */
function shownDefault(option: Option): string {
  const { default: value, kind } = option;
  if (value === null || (Array.isArray(value) && value.length === 0)) return 'none';
  if (kind === 'flag') return value ? 'on' : 'off';
  if ((kind === 'count' || kind === 'size') && value === 0) return '0, no limit or none';
  if (kind === 'seconds' && typeof value === 'number') return `${value} s`;
  return written(value, kind).replaceAll('\n', ', ');
}

export function SettingsPage() {
  const { state } = useShared();
  const options = useLoad('options', (c) => c.call('options', {}));
  const [words, setWords] = useState('');
  const all = options.data ?? [];
  const groups = [...new Set(all.map((o) => groupOf(o.name)))];
  const [tab, setTab] = useState('network');
  const active = groups.includes(tab) ? tab : (groups[0] ?? '');
  const query = words.trim().toLowerCase();
  const found = query
    ? all.filter((o) => `${o.name} ${o.about ?? ''}`.toLowerCase().includes(query))
    : all.filter((o) => groupOf(o.name) === active);
  const shownGroups = [...new Set(found.map((o) => groupOf(o.name)))];
  const tabsId = useId();
  const [mode, setMode] = useState<'options' | 'file'>('options');

  const moveTab = (event: KeyboardEvent<HTMLButtonElement>) => {
    const step = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : 0;
    if (!step) return;
    event.preventDefault();
    const next = groups[(groups.indexOf(active) + step + groups.length) % groups.length];
    if (!next) return;
    setTab(next);
    document.getElementById(`${tabsId}-${next}`)?.focus();
  };

  return (
    <Page
      title="Settings"
      note="Every option of the node. The other pages hold the ones most people need."
      actions={
        <fieldset className="flex">
          <legend className="sr-only">Edit</legend>
          {(
            [
              ['options', 'Options'],
              ['file', 'Settings file'],
            ] as const
          ).map(([value, label]) => (
            <button
              key={value}
              type="button"
              aria-pressed={mode === value}
              onClick={() => setMode(value)}
              className={`min-h-control border px-3 text-sm font-semibold not-first-of-type:-ml-px ${mode === value ? 'relative border-forest-800 bg-mint-100 text-forest-800' : 'border-line-strong bg-white text-muted hover:bg-mint-100'}`}
            >
              {label}
            </button>
          ))}
        </fieldset>
      }
    >
      <Panel>
        <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-5 gap-y-0.5">
          <dt className="text-muted">Settings file</dt>
          <dd className="break-all">{state.config}</dd>
          <dt className="text-muted">Store folder</dt>
          <dd className="break-all">{state.store}</dd>
          <dt className="text-muted">Version</dt>
          <dd>{state.version}</dd>
        </dl>
      </Panel>
      {mode === 'file' ? (
        <FileEditor saved={options.reload} />
      ) : (
        <Panel>
          <div className="mb-3 max-w-sm">
            <Field
              label="Find an option"
              type="search"
              placeholder="relays, quota, rate"
              value={words}
              onChange={(e) => setWords(e.target.value)}
            />
          </div>
          {!query && (
            <div
              role="tablist"
              aria-label="Option groups"
              className="mb-3 flex overflow-x-auto border-b border-line"
            >
              {groups.map((group) => (
                <button
                  key={group}
                  id={`${tabsId}-${group}`}
                  type="button"
                  role="tab"
                  aria-selected={group === active}
                  aria-controls={`${tabsId}-panel`}
                  tabIndex={group === active ? 0 : -1}
                  onClick={() => setTab(group)}
                  onKeyDown={moveTab}
                  className={`-mb-px shrink-0 border-b-2 px-3 py-2 text-sm font-semibold whitespace-nowrap ${group === active ? 'border-forest-600 text-ink' : 'border-transparent text-muted hover:text-ink'}`}
                >
                  {title(group)}
                </button>
              ))}
            </div>
          )}
          {options.data && found.length === 0 && (
            <p className="text-muted">No option has “{words}” in its name or description.</p>
          )}
          <div
            id={`${tabsId}-panel`}
            {...(query ? {} : { role: 'tabpanel', 'aria-labelledby': `${tabsId}-${active}` })}
          >
            {shownGroups.map((group) => (
              <section key={group} className="mb-4 last:mb-0">
                {query && <h3 className="mb-1 font-display font-bold">{title(group)}</h3>}
                {found
                  .filter((o) => groupOf(o.name) === group)
                  .map((option) => (
                    <OptionRow
                      key={`${option.name} ${written(option.value, option.kind)}`}
                      option={option}
                      reload={options.reload}
                    />
                  ))}
              </section>
            ))}
          </div>
        </Panel>
      )}
    </Page>
  );
}

/** The configuration file as text, checked as it is typed and saved only when the node accepts it. */
function FileEditor({ saved }: { saved: () => Promise<void> }) {
  const client = useClient();
  const { change } = useShared();
  const file = useLoad('configText', (c) => c.call('configText', undefined));
  const [text, setText] = useState<string>();
  const [check, setCheck] = useState<{ ok: boolean; error: string | null }>();
  const id = useId();
  const loaded = file.data?.text;
  const current = text ?? loaded ?? '';
  const edited = text !== undefined && text !== loaded;

  useEffect(() => {
    if (!edited) {
      setCheck(undefined);
      return;
    }
    let stale = false;
    const timer = window.setTimeout(() => {
      void client.call('checkConfig', { text: current }).then((result) => {
        if (!stale) setCheck(result);
      });
    }, 400);
    return () => {
      stale = true;
      window.clearTimeout(timer);
    };
  }, [client, current, edited]);

  return (
    <Panel>
      <div className="mb-2 flex flex-wrap items-baseline justify-between gap-2">
        <label htmlFor={id} className="font-semibold">
          {file.data?.path ?? 'Settings file'}
        </label>
        <span className="text-sm text-muted">
          Comments and layout are kept. The node checks the file before it is saved.
        </span>
      </div>
      <textarea
        id={id}
        value={current}
        rows={24}
        spellCheck={false}
        autoCapitalize="off"
        autoCorrect="off"
        aria-invalid={check?.ok === false}
        aria-describedby={`${id}-check`}
        onChange={(e) => setText(e.target.value)}
        className="w-full resize-y border border-line-strong bg-white px-3 py-2 font-mono text-sm leading-relaxed"
      />
      <div id={`${id}-check`} className="mt-2" aria-live="polite">
        {!edited ? (
          <p className="text-sm text-muted">No changes.</p>
        ) : !check ? (
          <p className="text-sm text-muted">Checking…</p>
        ) : check.ok ? (
          <Note tone="good" title="The node accepts this file." />
        ) : (
          <Note tone="bad" title="The node would refuse this file">
            <span className="font-mono text-sm whitespace-pre-wrap">{check.error}</span>
          </Note>
        )}
      </div>
      <div className="mt-3 flex flex-wrap gap-1.5">
        <ActionButton
          look="main"
          disabled={!edited || check?.ok !== true}
          action={async () => {
            await change(
              () => client.call('writeConfig', { text: current }),
              'The settings file is saved.',
            );
            await file.reload();
            setText(undefined);
            await saved();
          }}
        >
          Save
        </ActionButton>
        <ActionButton disabled={!edited} action={async () => setText(undefined)}>
          Discard changes
        </ActionButton>
      </div>
    </Panel>
  );
}

function OptionRow({ option, reload }: { option: Option; reload: () => Promise<void> }) {
  const client = useClient();
  const { change } = useShared();
  const id = useId();
  const set = (value: OptionValue) =>
    change(
      () => client.call('setOptions', { options: { [option.name]: value } }),
      `${option.name} is changed.`,
    ).then(reload);
  const changedHere = option.origin !== 'default';
  return (
    <div className="grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)] items-start gap-x-6 gap-y-2 border-b border-line-soft py-3 last:border-0 max-lg:grid-cols-1">
      <div className="min-w-0">
        <div className="flex flex-wrap items-center gap-2">
          <label htmlFor={id} id={`${id}-label`} className="font-semibold break-all">
            {option.name}
          </label>
          {changedHere && <Pill tone="good">changed</Pill>}
        </div>
        {option.about && <p className="mt-0.5 text-sm text-muted">{option.about}</p>}
        <p className="mt-0.5 text-xs text-muted">Default: {shownDefault(option)}</p>
      </div>
      <OptionControl id={id} option={option} set={set} />
    </div>
  );
}

const CONTROL =
  'min-h-control w-full min-w-0 border border-line-strong bg-white px-2.5 placeholder:text-muted';

/** The control for an option, by its kind. */
function OptionControl({
  id,
  option,
  set,
}: {
  id: string;
  option: Option;
  set: (value: OptionValue) => Promise<void>;
}) {
  const [text, setText] = useState(written(option.value, option.kind));
  const changed = text !== written(option.value, option.kind);
  const changedHere = option.origin !== 'default';
  const reset = changedHere && <ActionButton action={() => set(null)}>Use default</ActionButton>;

  if (option.kind === 'flag') {
    return (
      <div className="flex items-center gap-2">
        <Switch
          id={id}
          labelledBy={`${id}-label`}
          on={option.value === true}
          change={(on) => void set(on)}
        />
        <span className="text-sm text-muted">{option.value ? 'On' : 'Off'}</span>
        {reset}
      </div>
    );
  }

  if (option.kind === 'word') {
    return (
      <div className="flex items-center gap-2">
        <select
          id={id}
          value={String(option.value ?? '')}
          onChange={(e) => void set(e.target.value)}
          className={`select ${CONTROL}`}
        >
          {option.choices.map((choice) => (
            <option key={choice} value={choice}>
              {choice}
            </option>
          ))}
        </select>
        {reset}
      </div>
    );
  }

  const save = (
    <ActionButton look="main" action={() => set(readValue(text, option.kind))}>
      Save
    </ActionButton>
  );
  const hints: Partial<Record<OptionKind, { placeholder: string; suffix?: string }>> = {
    address: { placeholder: '0.0.0.0:4433' },
    count: { placeholder: '0' },
    size: { placeholder: '10 GiB' },
    seconds: { placeholder: '600', suffix: 'seconds' },
    path: { placeholder: '/full/path' },
    proxy: { placeholder: 'socks5h://127.0.0.1:9050' },
    list: { placeholder: 'One per line' },
  };
  const hint = hints[option.kind];

  return (
    <div className="flex items-start gap-2">
      <div className="flex min-w-0 flex-1 items-center gap-2">
        {option.kind === 'list' ? (
          <textarea
            id={id}
            value={text}
            rows={Math.max(2, Math.min(6, text.split('\n').length + 1))}
            placeholder={hint?.placeholder}
            spellCheck={false}
            onChange={(e) => setText(e.target.value)}
            className={`${CONTROL} py-1.5 font-mono text-sm`}
          />
        ) : (
          <input
            id={id}
            type="text"
            inputMode={option.kind === 'count' || option.kind === 'seconds' ? 'numeric' : undefined}
            value={text}
            placeholder={hint?.placeholder ?? 'not set'}
            spellCheck={false}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && changed) void set(readValue(text, option.kind));
            }}
            className={CONTROL}
          />
        )}
        {hint?.suffix && <span className="text-sm text-muted">{hint.suffix}</span>}
      </div>
      {changed ? save : reset}
    </div>
  );
}
