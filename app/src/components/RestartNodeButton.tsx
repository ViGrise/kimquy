import { useTranslation } from "react-i18next"
import { ActionButton, Icon, type Look } from "@/components/ui"
import { useRestartNode } from "@/services/node/node.hook"

/** Stops the node and starts it again, which takes the options that wait for a restart. */
export function RestartNodeButton({ look }: { look?: Look }) {
  const { t } = useTranslation()
  const restart = useRestartNode()
  return (
    <ActionButton look={look} action={() => restart.mutateAsync()}>
      <Icon name='restart' size={14} />
      {t("common.restartNode")}
    </ActionButton>
  )
}
