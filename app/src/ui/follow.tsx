import { useState } from 'react';
import { useClient } from '../api/context';
import { useShared } from '../app';
import { ActionButton, Button, Dialog, Field } from './kit';
import { SpaceSlider } from './space';

export const SUGGESTED_SPACE = 5e9;

/** Follows a catalog by its ID, or the one given. */
export function FollowButton({
  catalog,
  look,
  text = 'Follow a catalog',
}: {
  catalog?: { id: string; name: string };
  look?: 'main' | 'plain';
  text?: string;
}) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button look={look} onClick={() => setOpen(true)}>
        {text}
      </Button>
      {open && <FollowDialog catalog={catalog} close={() => setOpen(false)} />}
    </>
  );
}

function FollowDialog({
  catalog,
  close,
}: {
  catalog?: { id: string; name: string };
  close: () => void;
}) {
  const client = useClient();
  const { change } = useShared();
  const [id, setId] = useState(catalog?.id ?? '');
  const [space, setSpace] = useState(SUGGESTED_SPACE);
  const wanted = id.trim().toLowerCase();
  const valid = /^[0-9a-f]{64}$/.test(wanted);
  return (
    <Dialog title={catalog ? `Follow ${catalog.name}` : 'Follow a catalog'} close={close}>
      <div className="flex flex-col gap-3">
        {!catalog && (
          <Field
            label="Catalog ID"
            placeholder="64 letters and digits"
            value={id}
            onChange={(e) => setId(e.target.value)}
            note={id && !valid ? 'An ID has 64 digits and letters from a to f.' : undefined}
          />
        )}
        <SpaceSlider bytes={space} change={setSpace} />
        <p className="text-sm text-muted">
          The space holds pieces of the catalog’s files for everyone. You can search and read the
          catalog either way.
        </p>
        <div className="flex justify-end">
          <ActionButton
            look="main"
            disabled={!valid}
            action={async () => {
              await change(
                () => client.call('follow', { catalog: wanted, space }),
                'Following. Its files appear once another node has sent them.',
              );
              close();
            }}
          >
            Follow
          </ActionButton>
        </div>
      </div>
    </Dialog>
  );
}
