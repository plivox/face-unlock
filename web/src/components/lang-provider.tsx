import { useCallback, useEffect, useState } from "react"

import { currentLang, LangContext, storeLang, type Lang } from "@/lib/i18n"

/** Holds the interface language; changing it re-renders the texts, not the session. */
export function LangProvider({ children }: { children: React.ReactNode }) {
  const [lang, setState] = useState<Lang>(currentLang)
  const setLang = useCallback((next: Lang) => {
    storeLang(next)
    setState(next)
  }, [])
  useEffect(() => {
    document.documentElement.lang = lang
    document.title = lang === "fr" ? "Face Unlock · démo" : "Face Unlock · demo"
  }, [lang])
  return (
    <LangContext.Provider value={{ lang, setLang }}>
      {children}
    </LangContext.Provider>
  )
}
