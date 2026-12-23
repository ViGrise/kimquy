import type { ReactNode } from "react"
import { IconLabel } from "@/components/ui"
import { fileIcon } from "@/utils/fileType"

/** What names a file, after the icon for the type that its path tells. */
export const FileLabel = ({ path, children }: { path: string; children: ReactNode }) => (
  <IconLabel icon={fileIcon(path)}>{children}</IconLabel>
)
