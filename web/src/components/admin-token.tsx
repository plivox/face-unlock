import { useState } from "react"
import { KeyRoundIcon } from "lucide-react"

import { ADMIN_TOKEN_KEY } from "@/lib/api"
import { useT } from "@/lib/i18n"
import { Button } from "@/components/ui/button"
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card"
import { Input } from "@/components/ui/input"

/** The administrator token for this tab (`sessionStorage`), if it has been entered. */
export function savedAdminToken() {
  return sessionStorage.getItem(ADMIN_TOKEN_KEY) ?? ""
}

/** Asks for the administrator token (FACE_UNLOCK_ADMIN_TOKEN); it stays in this tab. */
export function AdminTokenCard({
  onSaved,
}: {
  onSaved: (token: string) => void
}) {
  const t = useT()
  const [draft, setDraft] = useState("")
  return (
    <Card className="mx-auto max-w-md">
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <KeyRoundIcon className="size-4" />{" "}
          {t("Jeton administrateur", "Admin token")}
        </CardTitle>
        <CardDescription>
          {t(
            "Ce service protège l'administration et la surveillance par FACE_UNLOCK_ADMIN_TOKEN. Le jeton reste dans cet onglet.",
            "This service protects administration and monitoring with FACE_UNLOCK_ADMIN_TOKEN. The token stays in this tab."
          )}
        </CardDescription>
      </CardHeader>
      <CardContent>
        <form
          className="flex gap-2"
          onSubmit={(e) => {
            e.preventDefault()
            sessionStorage.setItem(ADMIN_TOKEN_KEY, draft)
            onSaved(draft)
          }}
        >
          <Input
            type="password"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            placeholder={t("Jeton", "Token")}
            autoComplete="off"
          />
          <Button type="submit" disabled={!draft}>
            {t("Ouvrir", "Open")}
          </Button>
        </form>
      </CardContent>
    </Card>
  )
}
