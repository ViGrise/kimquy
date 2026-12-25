import type { IconName } from "@/components/ui"

/** The endings of the names of each type of file, with the icon that shows it. */
const TYPES: [icon: IconName, endings: string][] = [
  ["text", "pdf txt md rst rtf doc docx odt ps djvu tex log srt vtt"],
  ["book", "epub mobi azw3 fb2 cbz cbr"],
  ["image", "jpg jpeg png gif webp tif tiff bmp heic avif svg jp2 raw dng psd"],
  ["video", "mp4 m4v mov webm mkv avi mpg mpeg ogv wmv"],
  ["audio", "mp3 m4a aac ogg oga opus flac wav aif aiff mid midi wma"],
  ["archive", "zip tar gz tgz bz2 xz zst 7z rar iso warc wacz dmg deb rpm"],
  ["table", "csv tsv xls xlsx ods parquet sqlite db nc h5 hdf5"],
  ["code", "html htm css js ts json jsonl xml yaml yml toml py rs c h cpp java go sh sql ipynb"],
]

const ICONS = new Map(
  TYPES.flatMap(([icon, endings]) => endings.split(" ").map((ending) => [ending, icon] as const)),
)

/** The ending of the name of the file at `path`, in small letters. */
export const fileEnding = (path: string) => /[^/]\.([^./]+)$/.exec(path)?.[1]?.toLowerCase() ?? ""

/** The icon for the type of file that `path` names by its ending. */
export const fileIcon = (path: string): IconName => ICONS.get(fileEnding(path)) ?? "file"

/** Types the desktop app opens; others could run as a program or a page. */
const VIEWED =
  /\.(pdf|epub|txt|md|csv|json|jpe?g|png|gif|webp|tiff?|bmp|heic|mp3|m4a|ogg|opus|flac|wav|mp4|m4v|mov|webm|mkv)$/i

/** Whether the desktop app opens files of the type that `name` tells. */
export const isViewed = (name: string) => VIEWED.test(name)
