import { useState } from 'react';
import { useClient, useLoad } from '../api/context';
import type { Option, OptionValue } from '../api/types';
import { useShared } from '../app';
import { ActionButton, Field, Page, Panel, PanelTitle, Pill } from '../ui/kit';

/** An option's value as it is written in the field. */
export function written(value: OptionValue): string {
  if (value === null) return '';
  return Array.isArray(value) ? value.join(', ') : String(value);
}

/** What the person wrote, as the kind of value the option had. */
export function readValue(text: string, before: OptionValue): OptionValue {
  const trimmed = text.trim();
  if (Array.isArray(before)) return trimmed ? trimmed.split(/\s*,\s*/).filter(Boolean) : [];
  if (trimmed === '') return null;
  if (typeof before === 'number' && /^\d+$/.test(trimmed)) return Number(trimmed);
  if (trimmed === 'true' || trimmed === 'false') return trimmed === 'true';
  return trimmed;
}

export function SettingsPage() {
  const { state } = useShared();
  const options = useLoad('options', (c) => c.call('options', {}));
  const [words, setWords] = useState('');
  const shown = (options.data ?? []).filter((o) => o.name.includes(words.trim().toLowerCase()));
  const groups = [...new Set(shown.map((o) => o.name.split('.')[0] ?? ''))];
  return (
    <Page
      title="Settings"
      note="Every option of the node. The other pages hold the ones most people need."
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
      <Panel>
        <div className="mb-3 max-w-sm">
          <Field
            label="Find an option"
            type="search"
            placeholder="serve, relays, quota"
            value={words}
            onChange={(e) => setWords(e.target.value)}
          />
        </div>
        {options.data && shown.length === 0 && (
          <p className="text-muted">No option has “{words}” in its name.</p>
        )}
        {groups.map((group) => (
          <section key={group} className="mb-4 last:mb-0">
            <PanelTitle>{group}</PanelTitle>
            {shown
              .filter((o) => o.name.startsWith(`${group}.`))
              .map((option) => (
                <OptionRow
                  key={`${option.name} ${written(option.value)}`}
                  option={option}
                  reload={options.reload}
                />
              ))}
          </section>
        ))}
      </Panel>
    </Page>
  );
}

function OptionRow({ option, reload }: { option: Option; reload: () => Promise<void> }) {
  const client = useClient();
  const { change } = useShared();
  const [text, setText] = useState(written(option.value));
  const set = (value: OptionValue) =>
    change(
      () => client.call('setOptions', { options: { [option.name]: value } }),
      `${option.name} is changed.`,
    ).then(reload);
  const changed = text !== written(option.value);
  return (
    <div className="flex flex-wrap items-center gap-x-4 gap-y-1 border-b border-line-soft py-1 last:border-0">
      <div className="flex min-w-0 flex-[1_1_260px] flex-wrap items-center gap-2">
        <span className="font-medium break-all">{option.name}</span>
        {option.origin !== 'default' && <Pill tone="good">changed</Pill>}
      </div>
      <div className="flex flex-[1_1_320px] items-center gap-2">
        <input
          aria-label={option.name}
          value={text}
          placeholder="not set"
          spellCheck={false}
          onChange={(e) => setText(e.target.value)}
          className="min-h-control min-w-0 flex-1 border border-line-strong px-2.5 placeholder:text-muted"
        />
        {changed ? (
          <ActionButton look="main" action={() => set(readValue(text, option.value))}>
            Save
          </ActionButton>
        ) : (
          option.origin !== 'default' && (
            <ActionButton action={() => set(null)}>Use default</ActionButton>
          )
        )}
      </div>
    </div>
  );
}
