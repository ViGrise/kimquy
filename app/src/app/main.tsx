import { StrictMode } from "react"
import { createRoot } from "react-dom/client"
import { BrowserRouter } from "react-router"
import i18n from "@/i18n"
import { connect } from "@/services/common/client"
import { followAppearance } from "@/utils/appearance"
import { App } from "."

followAppearance()

const root = document.getElementById("root")
if (root) {
  connect().then(
    (client) =>
      createRoot(root).render(
        <StrictMode>
          <BrowserRouter>
            <App client={client} />
          </BrowserRouter>
        </StrictMode>,
      ),
    (error: Error) => {
      root.textContent = i18n.t("layout.couldNotStart", { reason: error.message })
    },
  )
}
