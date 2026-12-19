import { useClient } from '../api/context';
import { useShared } from '../app';
import { fileName } from '../format';
import { ActionButton } from './kit';

/** Types the desktop app opens; others could run as a program or a page. */
const VIEWED =
  /\.(pdf|epub|txt|md|csv|json|jpe?g|png|gif|webp|tiff?|bmp|heic|mp3|m4a|ogg|opus|flac|wav|mp4|m4v|mov|webm|mkv)$/i;

export function FileActions({ content, path }: { content: string; path: string }) {
  const client = useClient();
  const { say } = useShared();
  const name = fileName(path);
  if (!client.desktop) {
    return <ActionButton action={() => client.saveFile(content, name)}>Download</ActionButton>;
  }
  return (
    <span className="inline-flex gap-1.5">
      {VIEWED.test(name) && (
        <ActionButton action={() => client.openFile(content)}>Open</ActionButton>
      )}
      <ActionButton
        action={async () => {
          await client.saveFile(content, name);
          say(`${name} is checked and saved.`);
        }}
      >
        Save
      </ActionButton>
    </span>
  );
}
