import { useTranslation } from "react-i18next"
import { useParams } from "react-router"
import { Page, PageTabs } from "@/components/ui"
import { ROUTER, networkPath } from "@/config/router"
import { useNode } from "@/services/node/node.hook"
import { Contacts } from "./components/Contacts"
import { Invites } from "./components/Invites"
import { NetworkMap } from "./components/NetworkMap"
import { Relays } from "./components/Relays"

export default function NetworkPage() {
  const { t } = useTranslation()
  const { tab } = useParams()
  const { overview } = useNode()
  return (
    <Page
      title={t("network.title")}
      note={
        overview.contacts > 0
          ? t("network.contacts", { count: overview.contacts })
          : t("network.noContacts")
      }
    >
      <PageTabs
        label={t("network.title")}
        tabs={[
          { to: ROUTER.NETWORK, name: t("network.tabs.overview") },
          { to: networkPath("invites"), name: t("network.tabs.invites") },
          {
            to: networkPath("contacts"),
            name: t("network.tabs.contacts"),
            count: overview.contacts,
          },
          { to: networkPath("relays"), name: t("network.tabs.relays") },
        ]}
      />
      {tab === "invites" ? (
        <Invites />
      ) : tab === "contacts" ? (
        <Contacts />
      ) : tab === "relays" ? (
        <Relays />
      ) : (
        <NetworkMap />
      )}
    </Page>
  )
}
