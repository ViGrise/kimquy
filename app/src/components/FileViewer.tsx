import { useEffect, useMemo, useState } from "react"
import { useTranslation } from "react-i18next"
import { Button, Loading, Modal, Problem } from "@/components/ui"
import { useFileContent } from "@/services/files/content.hook"
import type { Book } from "@/utils/epub"
import { fileName } from "@/utils/format"
import type { ViewKind } from "@/utils/viewer"

const FRAME = "h-full w-full border border-line-soft bg-white"

/** Shows a file on the page, without leaving a copy on this computer. */
export function FileViewer({
  id,
  path,
  view,
  read,
  close,
}: {
  /** What tells this file from others. */
  id: string
  path: string
  view: { kind: ViewKind; type: string }
  read: () => Promise<Blob>
  close: () => void
}) {
  const { t } = useTranslation()
  const content = useFileContent(id, read)
  return (
    <Modal title={fileName(path)} close={close} large>
      <div className='h-[calc(100dvh-150px)]'>
        {content.isPending && <Loading text={t("viewer.loading")} />}
        {content.error && <Problem>{content.error.message}</Problem>}
        {content.data && <Shown content={content.data} name={fileName(path)} view={view} />}
      </div>
    </Modal>
  )
}

function Shown({
  content,
  name,
  view: { kind, type },
}: {
  content: Blob
  name: string
  view: { kind: ViewKind; type: string }
}) {
  if (kind === "text") return <Text content={content} />
  if (kind === "epub") return <Pages content={content} />
  return <Media content={content} name={name} kind={kind} type={type} />
}

function Media({
  content,
  name,
  kind,
  type,
}: {
  content: Blob
  name: string
  kind: ViewKind
  type: string
}) {
  const [address, setAddress] = useState<string>()
  const [broken, setBroken] = useState(false)
  useEffect(() => {
    const made = URL.createObjectURL(new Blob([content], { type }))
    setAddress(made)
    return () => URL.revokeObjectURL(made)
  }, [content, type])
  if (broken) return <Broken />
  if (!address) return null
  const failed = () => setBroken(true)
  switch (kind) {
    case "image":
      return (
        <img src={address} alt={name} onError={failed} className='m-auto h-full object-contain' />
      )
    case "audio":
      return <audio src={address} controls onError={failed} className='w-full' />
    case "video":
      return <video src={address} controls onError={failed} className='h-full w-full bg-black' />
    default:
      return <iframe src={address} title={name} className={FRAME} />
  }
}

/** Text in UTF-8, or in UTF-16 when it begins with its mark. */
function Text({ content }: { content: Blob }) {
  const [text, setText] = useState<string>()
  useEffect(() => {
    let shown = true
    void content.arrayBuffer().then((bytes) => {
      const [first, second] = new Uint8Array(bytes)
      const wide = first === 0xff && second === 0xfe ? "utf-16le" : "utf-16be"
      const marked = (first === 0xff && second === 0xfe) || (first === 0xfe && second === 0xff)
      if (shown) setText(new TextDecoder(marked ? wide : "utf-8").decode(bytes))
    })
    return () => {
      shown = false
    }
  }, [content])
  return (
    <pre
      dir='auto'
      tabIndex={0}
      className='h-full overflow-auto border border-line-soft p-3 text-sm whitespace-pre-wrap wrap-anywhere'
    >
      {text}
    </pre>
  )
}

/** A book, a part at a time. */
function Pages({ content }: { content: Blob }) {
  const { t } = useTranslation()
  const [book, setBook] = useState<Book | "broken">()
  const [part, setPart] = useState(0)
  useEffect(() => {
    let shown = true
    const open = async () => {
      const [{ openBook }, bytes] = await Promise.all([
        import("@/utils/epub"),
        content.arrayBuffer(),
      ])
      return openBook(new Uint8Array(bytes))
    }
    open().then(
      (opened) => shown && setBook(opened),
      () => shown && setBook("broken"),
    )
    return () => {
      shown = false
    }
  }, [content])
  const page = useMemo(() => {
    if (!book || book === "broken") return undefined
    try {
      return book.page(part)
    } catch {
      return null
    }
  }, [book, part])
  if (book === "broken") return <Broken />
  if (!book) return <Loading text={t("viewer.loading")} />
  return (
    <div className='flex h-full flex-col gap-2'>
      <div className='min-h-0 flex-1'>
        {page ? (
          // Nothing in the frame runs, and it reaches neither this page nor the network.
          <iframe
            key={part}
            sandbox=''
            srcDoc={page}
            title={t("viewer.part", { at: part + 1, all: book.parts })}
            className={FRAME}
          />
        ) : (
          <Broken />
        )}
      </div>
      <div
        className='flex shrink-0 items-center justify-between gap-2'
        dir={book.rtl ? "rtl" : undefined}
      >
        <Button disabled={part === 0} onClick={() => setPart(part - 1)}>
          {t("viewer.previous")}
        </Button>
        <span role='status' className='text-sm text-muted tabular-nums'>
          {t("viewer.part", { at: part + 1, all: book.parts })}
        </span>
        <Button disabled={part + 1 >= book.parts} onClick={() => setPart(part + 1)}>
          {t("viewer.next")}
        </Button>
      </div>
    </div>
  )
}

function Broken() {
  const { t } = useTranslation()
  return <p className='text-muted'>{t("viewer.broken")}</p>
}
