import type { ReactNode } from "react"
import { Toaster } from "react-hot-toast"
import { useTranslation } from "react-i18next"
import type { Client } from "@/services/common/client.type"
import { ClientProvider } from "./ClientProvider"
import { I18nProvider } from "./I18nProvider"
import { QueryProvider } from "./QueryProvider"

export interface ProvidersProps {
  client: Client
  children: ReactNode
}

export function Providers({ client, children }: ProvidersProps) {
  const { i18n } = useTranslation()
  return (
    <ClientProvider client={client}>
      <QueryProvider>
        <I18nProvider>
          <Toaster
            position={i18n.dir() === "rtl" ? "bottom-left" : "bottom-right"}
            toastOptions={{
              className: "!rounded-none !bg-forest-900 !text-mint-100 !text-sm !shadow-none",
              success: { iconTheme: { primary: "#b4e5c5", secondary: "#173a29" } },
              error: { iconTheme: { primary: "#c96c65", secondary: "#f9e8e6" } },
            }}
          />
          {children}
        </I18nProvider>
      </QueryProvider>
    </ClientProvider>
  )
}
