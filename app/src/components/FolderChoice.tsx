import { useTranslation } from "react-i18next"
import { Button, Icon, Loading, Problem } from "@/components/ui"
import { folderOf, pathBelow } from "@/utils/paths"

/** Shows folders, one folder at a time, to pick the one that is open. */
export function FolderChoice({
  at,
  open,
  top,
  pages,
  closed,
}: {
  /** The path of the folder that is open; empty for the top folder. */
  at: string
  open: (path: string) => void
  /** What the top folder is called. */
  top: string
  /** What the open folder holds, a page at a time and its folders first. */
  pages: {
    data?: { pages: { folders: { name: string }[]; files: unknown[] }[] }
    error: Error | null
    isPending: boolean
    hasNextPage: boolean
    isFetchingNextPage: boolean
    fetchNextPage: () => Promise<unknown>
  }
  /** Whether the folder at a path cannot be opened. */
  closed?: (path: string) => boolean
}) {
  const { t } = useTranslation()
  const shown = pages.data?.pages ?? []
  const folders = shown.flatMap((page) => page.folders)
  // The files of a folder come after its folders.
  const more = pages.hasNextPage && shown.at(-1)?.files.length === 0
  return (
    <>
      <div className='flex items-center gap-2'>
        <Button disabled={!at} onClick={() => open(folderOf(at))}>
          <Icon name='up' />
          {t("browse.up")}
        </Button>
        <bdi className='min-w-0 flex-1 text-sm break-all'>{at || top}</bdi>
      </div>
      {pages.error && <Problem>{pages.error.message}</Problem>}
      <ul aria-label={at || top} className='h-64 overflow-y-auto border border-line-strong'>
        {folders.map(({ name }) => (
          <li key={name}>
            <button
              type='button'
              disabled={closed?.(pathBelow(at, name))}
              className='flex min-h-control w-full items-center gap-2 px-2 text-start hover:bg-paper disabled:opacity-55'
              onClick={() => open(pathBelow(at, name))}
            >
              <span className='shrink-0 text-accent'>
                <Icon name='folder' />
              </span>
              <bdi className='min-w-0 truncate'>{name}</bdi>
            </button>
          </li>
        ))}
        {pages.isPending && (
          <li className='p-2'>
            <Loading text={t("browse.loading")} />
          </li>
        )}
        {pages.data && folders.length === 0 && (
          <li className='p-2 text-muted'>{t("browse.noFolders")}</li>
        )}
        {more && (
          <li className='p-2'>
            <Button loading={pages.isFetchingNextPage} onClick={() => void pages.fetchNextPage()}>
              {t("catalog.files.more")}
            </Button>
          </li>
        )}
      </ul>
    </>
  )
}
