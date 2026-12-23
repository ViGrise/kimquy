import { StrictMode } from "react"
import { createRoot } from "react-dom/client"
import { BrowserRouter } from "react-router"
import i18n, { speak } from "@/i18n"
import { connect } from "@/services/common/client"
import { connectAsGuest } from "@/services/guest/guest.service"
import { chosenLanguage, followAppearance } from "@/utils/appearance"
import { App } from "."
import { GuestApp } from "./guest"

followAppearance()

const root = document.getElementById("root")
if (root) {
  // The first page shows once its texts are there, so no other language flashes by.
  const pages = async () => {
    const guest = await connectAsGuest()
    if (guest) return <GuestApp client={guest} />
    return (
      <BrowserRouter>
        <App client={await connect()} />
      </BrowserRouter>
    )
  }
  Promise.all([pages(), speak(chosenLanguage())]).then(
    ([shown]) => createRoot(root).render(<StrictMode>{shown}</StrictMode>),
    (error: Error) => {
      root.textContent = i18n.t("layout.couldNotStart", { reason: error.message })
    },
  )
}
