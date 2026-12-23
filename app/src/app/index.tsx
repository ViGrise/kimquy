import { useState } from "react"
import { createBrowserRouter } from "react-router"
import { RouterProvider } from "react-router/dom"
import { Providers } from "@/providers"
import type { Client } from "@/services/common/client.type"
import Router from "./router"

export function App({ client }: { client: Client }) {
  // Pages that hold back a change of address need a router of this kind.
  const [router] = useState(() => createBrowserRouter([{ path: "*", element: <Router /> }]))
  return (
    <Providers client={client}>
      <RouterProvider router={router} />
    </Providers>
  )
}
