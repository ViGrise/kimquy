import { BrowserRouter, Route, Routes } from "react-router"
import { ROUTER } from "@/config/router"
import { GuestProvider } from "@/providers/GuestProvider"
import type { GuestClient } from "@/services/guest/guest.type"
import { CatalogPage } from "./components/CatalogPage"
import { CatalogsPage } from "./components/CatalogsPage"
import { Header } from "./components/Header"
import { OverviewPage } from "./components/OverviewPage"

/** The pages for guests, who look at what a node shows and change nothing. */
export const GuestApp = ({ client }: { client: GuestClient }) => (
  <GuestProvider client={client}>
    <BrowserRouter>
      <div className='flex h-dvh flex-col'>
        <Header />
        <Routes>
          <Route path={ROUTER.CATALOG} element={<CatalogPage />} />
          {client.showsNode && <Route path={ROUTER.OVERVIEW} element={<OverviewPage />} />}
          {/* The first page of a node that shows nothing of itself. */}
          <Route path={ROUTER.NOT_FOUND} element={<CatalogsPage />} />
        </Routes>
      </div>
    </BrowserRouter>
  </GuestProvider>
)
