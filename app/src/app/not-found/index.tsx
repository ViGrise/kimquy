import { useTranslation } from "react-i18next"
import { Link } from "react-router"
import { Page, buttonClassName } from "@/components/ui"
import { ROUTER } from "@/config/router"

export default function NotFoundPage() {
  const { t } = useTranslation()
  return (
    <Page title={t("notFound.title")}>
      <p className='text-muted'>{t("notFound.text")}</p>
      <div>
        <Link to={ROUTER.OVERVIEW} className={buttonClassName("main")}>
          {t("notFound.home")}
        </Link>
      </div>
    </Page>
  )
}
