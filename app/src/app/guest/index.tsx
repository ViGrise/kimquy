import { BrowserRouter, Route, Routes } from "react-router"
import { ROUTER } from "@/config/router"
import { GuestProvider } from "@/providers/GuestProvider"
import type { GuestClient } from "@/services/guest/guest.type"
import { CatalogPage } from "./components/CatalogPage"
import { Header } from "./components/Header"
import { HomePage } from "./components/HomePage"
import { NodePage } from "./components/NodePage"

/** The pages for guests, who look at what a node shows and change nothing. */
export const GuestApp = ({ client }: { client: GuestClient }) => (
  <GuestProvider client={client}>
    <BrowserRouter>
      <div className='flex h-dvh flex-col'>
        <Header />
        <Routes>
          <Route path={ROUTER.CATALOG} element={<CatalogPage />} />
          {client.showsNode && <Route path={ROUTER.GUEST_NODE} element={<NodePage />} />}
          <Route path={ROUTER.NOT_FOUND} element={<HomePage />} />
        </Routes>
      </div>
    </BrowserRouter>
  </GuestProvider>
)
