import { Navigate, Route, Routes } from "react-router"
import CatalogPage from "@/app/catalog"
import CatalogsPage from "@/app/catalogs"
import ExplorePage from "@/app/explore"
import FilesPage from "@/app/files"
import NetworkPage from "@/app/network"
import NotFoundPage from "@/app/not-found"
import OverviewPage from "@/app/overview"
import SettingsPage from "@/app/settings"
import TerminalPage from "@/app/terminal"
import TransfersPage from "@/app/transfers"
import { ROUTER } from "@/config/router"
import Layout from "./layout"

export default function Router() {
  return (
    <Routes>
      <Route element={<Layout />}>
        <Route path={ROUTER.OVERVIEW} element={<OverviewPage />} />
        <Route path={ROUTER.OVERVIEW_ALIAS} element={<OverviewPage />} />
        <Route path={ROUTER.EXPLORE} element={<ExplorePage />} />
        <Route path={ROUTER.CATALOG} element={<CatalogPage />} />
        <Route path={ROUTER.CATALOG_TAB} element={<CatalogPage />} />
        <Route path={ROUTER.CATALOGS} element={<CatalogsPage />} />
        <Route path={ROUTER.FILES} element={<FilesPage />} />
        <Route path={ROUTER.TRANSFERS} element={<TransfersPage />} />
        <Route path={ROUTER.PUBLISHING} element={<Navigate to={ROUTER.CATALOGS} replace />} />
        <Route path={ROUTER.NETWORK} element={<NetworkPage />} />
        <Route path={ROUTER.NETWORK_TAB} element={<NetworkPage />} />
        <Route path={ROUTER.TERMINAL} element={<TerminalPage />} />
        <Route path={ROUTER.SETTINGS} element={<SettingsPage />} />
        <Route path={ROUTER.SETTINGS_TAB} element={<SettingsPage />} />
        <Route path={ROUTER.NOT_FOUND} element={<NotFoundPage />} />
      </Route>
    </Routes>
  )
}
