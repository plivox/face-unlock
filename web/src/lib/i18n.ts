import { createContext, useCallback, useContext } from "react"

/** Interface languages. French stays the reference; English sits next to it. */
export type Lang = "fr" | "en"

/** A text in both languages. */
export interface T {
  fr: string
  en: string
}

const STORAGE_KEY = "face-unlock-lang"

/** Saved choice, otherwise the browser's language (French if it starts with "fr"). */
function initialLang(): Lang {
  try {
    const saved = localStorage.getItem(STORAGE_KEY)
    if (saved === "fr" || saved === "en") return saved
  } catch {
    // Storage unavailable (private mode): fall back to the browser's language.
  }
  return navigator.language.toLowerCase().startsWith("fr") ? "fr" : "en"
}

let current: Lang = initialLang()

/** The current language, for code outside React (formatting, the session hook). */
export const currentLang = () => current

/** Changes the language for the whole page and remembers it. */
export function storeLang(lang: Lang) {
  current = lang
  document.documentElement.lang = lang
  try {
    localStorage.setItem(STORAGE_KEY, lang)
  } catch {
    // Not remembered, but still applied.
  }
}

/** `tr("Commencer", "Start")` outside React: the text in the current language. */
export const tr = (fr: string, en: string) => (current === "fr" ? fr : en)

/** The text of `t` in the current language. */
export const pick = (t: T) => t[current]

/** Locale for numbers and dates: comma decimals in French. */
export const numberLocale = () => (current === "fr" ? "fr-CH" : "en-GB")

export const LangContext = createContext<{
  lang: Lang
  setLang: (lang: Lang) => void
}>({ lang: current, setLang: storeLang })

export const useLang = () => useContext(LangContext)

/**
 * `t("Commencer", "Start")`: the text in the current language. Components that
 * call it re-render when the language changes.
 */
export function useT() {
  const { lang } = useContext(LangContext)
  return useCallback(
    (fr: string, en: string) => (lang === "fr" ? fr : en),
    [lang]
  )
}
