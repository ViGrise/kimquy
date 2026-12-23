import { useState } from "react"
import { useTranslation } from "react-i18next"
import { Field, Select } from "@/components/ui"
import { LICENSES } from "@/services/publishing/publishing.constant"
import type { LicenseClaim } from "@/services/publishing/publishing.type"
import { codesIn } from "@/utils/format"

/** The license fields as typed; an empty `license` is none. */
export interface LicenseDraft {
  license: string
  credit: string
  basis: string
  where: string
}

export const useLicenseDraft = (license: string) =>
  useState<LicenseDraft>({ license, credit: "", basis: "", where: "" })

/** What the fields claim, once nothing a license needs is missing. */
export function claimOf({ license, credit, basis, where }: LicenseDraft): LicenseClaim | undefined {
  if (!license) return undefined
  if (license !== "public-domain") return { license, attribution: credit.trim() || undefined }
  const jurisdictions = codesIn(where).map((code) => code.toUpperCase())
  if (!basis.trim() || jurisdictions.length === 0) return undefined
  return { license, basis: basis.trim(), jurisdictions }
}

/** A license, with the fields that it needs. */
export function LicenseFields({
  label,
  none,
  draft,
  change,
}: {
  label: string
  /** The text of the choice of no license; without it, one must be chosen. */
  none?: string
  draft: LicenseDraft
  change: (draft: LicenseDraft) => void
}) {
  const { t } = useTranslation()
  const options = LICENSES.map((id): [string, string] => [id, t(`publishing.licenses.${id}`)])
  const { license, credit, basis, where } = draft
  return (
    <>
      <Select
        label={label}
        value={license}
        options={none === undefined ? options : [["", none], ...options]}
        change={(license) => change({ ...draft, license })}
      />
      {license === "public-domain" ? (
        <>
          <Field
            label={t("publishing.file.basis")}
            required
            placeholder={t("publishing.file.basisPlaceholder")}
            value={basis}
            onChange={(e) => change({ ...draft, basis: e.target.value })}
          />
          <Field
            label={t("publishing.file.where")}
            required
            placeholder={t("publishing.file.wherePlaceholder")}
            value={where}
            onChange={(e) => change({ ...draft, where: e.target.value })}
          />
        </>
      ) : (
        license && (
          <Field
            label={t("publishing.file.credit")}
            value={credit}
            onChange={(e) => change({ ...draft, credit: e.target.value })}
            note={t("publishing.file.creditNote")}
          />
        )
      )}
      {license === "LicenseRef-own-work" && (
        <p className='text-sm text-warn-ink'>{t("publishing.file.ownWork")}</p>
      )}
    </>
  )
}
