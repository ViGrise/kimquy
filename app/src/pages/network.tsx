import { type FormEvent, useState } from 'react';
import { useClient, useLoad } from '../api/context';
import type { OptionValue } from '../api/types';
import { useShared } from '../app';
import { count } from '../format';
import { ActionButton, Button, Field, Page, Panel, PanelTitle, Problem, Toggle } from '../ui/kit';

const list = (value: OptionValue | undefined) => (Array.isArray(value) ? value : []);

function useNodeOptions() {
  const client = useClient();
  const { change } = useShared();
  const options = useLoad('options', (c) => c.call('options', {}));
  return {
    loaded: options.data !== undefined,
    value: (name: string) => options.data?.find((o) => o.name === name)?.value,
    set: async (next: Record<string, OptionValue>, done: string) => {
      await change(() => client.call('setOptions', { options: next }), done);
      await options.reload();
    },
  };
}

/** Adds the invite of another node, through which this one joins. */
export function JoinForm() {
  const { value, set, loaded } = useNodeOptions();
  const [invite, setInvite] = useState('');
  const [error, setError] = useState<string>();
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setError(undefined);
    const seeds = list(value('network.seeds'));
    const added = invite.trim();
    try {
      await set({ 'network.seeds': [...new Set([...seeds, added])] }, 'Joining through that node.');
      setInvite('');
    } catch (e) {
      setError((e as Error).message);
    }
  };
  return (
    <form onSubmit={submit} className="flex flex-col gap-2">
      <Field
        label="Invite of another node"
        placeholder="kimquy1:…"
        value={invite}
        onChange={(e) => setInvite(e.target.value)}
      />
      <div>
        <Button
          type="submit"
          look="main"
          disabled={!loaded || !invite.trim().startsWith('kimquy1:')}
        >
          Join
        </Button>
      </div>
      {error && <Problem>{error}</Problem>}
    </form>
  );
}

export function NetworkPage() {
  const { overview, say } = useShared();
  const { value, set, loaded } = useNodeOptions();
  const [relay, setRelay] = useState('');
  const [error, setError] = useState<string>();
  const relays = list(value('network.relays'));
  const seeds = list(value('network.seeds'));
  const hidden = value('network.address') === 'relay-only';
  const copy = (text: string, what: string) =>
    navigator.clipboard.writeText(text).then(() => say(`${what} copied.`));
  return (
    <Page
      title="Network"
      note={
        overview.contacts > 0
          ? `This node knows ${count(overview.contacts, 'other node')}.`
          : 'This node knows no other node yet.'
      }
    >
      <div className="flex flex-wrap items-start gap-2.5">
        <Panel className="flex-[1_1_380px]">
          <PanelTitle note="Another node joins the network through this one with it.">
            Your invite
          </PanelTitle>
          {overview.invite ? (
            <div className="flex flex-col gap-2">
              <code className="max-h-28 overflow-y-auto bg-paper p-2.5 text-sm break-all">
                {overview.invite}
              </code>
              <div>
                <Button look="main" onClick={() => copy(overview.invite ?? '', 'Invite')}>
                  Copy invite
                </Button>
              </div>
            </div>
          ) : (
            <p className="text-muted">
              Others cannot reach this node yet. It has no public address, and no relay answered.
            </p>
          )}
          <div className="mt-3 border-t border-line-soft pt-2.5">
            <h3 className="text-sm font-semibold">Node ID</h3>
            <code className="block text-sm break-all text-muted">{overview.publicKey}</code>
          </div>
        </Panel>
        <Panel className="flex-[1_1_380px]">
          <PanelTitle
            note={
              seeds.length > 0
                ? `${count(seeds.length, 'invite')} in use at each start`
                : 'Someone who runs a node gives you its invite.'
            }
          >
            Join through another node
          </PanelTitle>
          <JoinForm />
        </Panel>
      </div>
      {loaded && (
        <Panel>
          <PanelTitle note="A relay carries encrypted traffic for nodes that cannot connect directly.">
            Relays
          </PanelTitle>
          <ul className="mb-2 flex flex-col">
            {relays.map((url) => (
              <li
                key={url}
                className="flex items-center justify-between gap-3 border-b border-line-soft py-1"
              >
                <span className="min-w-0 break-all">{url}</span>
                <ActionButton
                  action={() =>
                    set(
                      { 'network.relays': relays.filter((other) => other !== url) },
                      'Relay removed.',
                    )
                  }
                >
                  Remove
                </ActionButton>
              </li>
            ))}
          </ul>
          <div className="flex flex-wrap items-end gap-2">
            <Field
              label="Relay address"
              placeholder="https://relay.example.org"
              value={relay}
              onChange={(e) => setRelay(e.target.value)}
            />
            <ActionButton
              disabled={!/^https?:\/\/./.test(relay.trim())}
              action={async () => {
                await set(
                  { 'network.relays': [...new Set([...relays, relay.trim()])] },
                  'Relay added.',
                );
                setRelay('');
              }}
            >
              Add relay
            </ActionButton>
          </div>
          <div className="mt-2">
            <Toggle
              label="Hide this node’s IP address"
              note="Everything goes through the relays, which is slower. Needs at least one relay."
              on={hidden}
              change={(on) => {
                setError(undefined);
                // A port to listen on is refused together with a hidden address.
                const next: Record<string, OptionValue> = on
                  ? { 'network.address': 'relay-only', 'network.bind': null }
                  : { 'network.address': 'public' };
                set(
                  next,
                  on ? 'Other nodes see only your relay.' : 'Direct connections are back.',
                ).catch((e: Error) => setError(e.message));
              }}
            />
          </div>
          {error && <Problem>{error}</Problem>}
        </Panel>
      )}
    </Page>
  );
}
