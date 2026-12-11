import { useEffect, useState } from "react"
import { RotateCcwIcon, SaveIcon, SlidersHorizontalIcon } from "lucide-react"
import { toast } from "sonner"

import {
  api,
  HttpError,
  type LivenessMode,
  type Settings,
  type SettingsReport,
} from "@/lib/api"
import { useLang, useT } from "@/lib/i18n"
import { fmt, LIVENESS } from "@/lib/labels"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from "@/components/ui/card"
import { Input } from "@/components/ui/input"
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select"
import { Skeleton } from "@/components/ui/skeleton"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"

const MODES: LivenessMode[] = ["challenge", "shadow", "auto", "passive", "both"]
const PASSIVE: LivenessMode[] = ["auto", "passive", "both"]

/** Text fields as typed, so that "0," does not jump while typing. */
type Draft = Record<
  "threshold" | "margin" | "passive_threshold" | "passive_frames",
  string
> & { liveness: LivenessMode; challenge_steps: number }

const toDraft = (s: Settings): Draft => ({
  threshold: String(s.threshold),
  margin: String(s.margin),
  passive_threshold: String(s.passive_threshold),
  passive_frames: String(s.passive_frames),
  liveness: s.liveness,
  challenge_steps: s.challenge_steps,
})

const num = (v: string) => Number(v.replace(",", "."))

/** Decision settings that the service applies to new sessions at once. */
export function SettingsCard({
  passiveAvailable,
  onChanged,
}: {
  passiveAvailable: boolean
  onChanged: () => void
}) {
  const t = useT()
  const { lang } = useLang()
  const [report, setReport] = useState<SettingsReport | null>(null)
  const [draft, setDraft] = useState<Draft | null>(null)
  const [busy, setBusy] = useState(false)
  const [invalid, setInvalid] = useState<string | null>(null)

  useEffect(() => {
    api
      .settings()
      .then((r) => {
        setReport(r)
        setDraft(toDraft(r.settings))
      })
      .catch(() => setReport(null))
  }, [])

  if (!report || !draft) return <Skeleton className="h-96 rounded-xl" />

  const current = report.settings
  const patch: Partial<Settings> = {}
  if (num(draft.threshold) !== current.threshold)
    patch.threshold = num(draft.threshold)
  if (num(draft.margin) !== current.margin) patch.margin = num(draft.margin)
  if (num(draft.passive_threshold) !== current.passive_threshold)
    patch.passive_threshold = num(draft.passive_threshold)
  if (num(draft.passive_frames) !== current.passive_frames)
    patch.passive_frames = num(draft.passive_frames)
  if (draft.liveness !== current.liveness) patch.liveness = draft.liveness
  if (draft.challenge_steps !== current.challenge_steps)
    patch.challenge_steps = draft.challenge_steps
  const changed = Object.keys(patch).length > 0

  const done = (r: SettingsReport, message: string) => {
    setReport(r)
    setDraft(toDraft(r.settings))
    setInvalid(null)
    onChanged()
    toast.success(message)
  }
  const fail = (e: unknown) => {
    if (e instanceof HttpError && e.body?.detail === "invalid_setting") {
      setInvalid(e.body.field ?? null)
    } else if (
      e instanceof HttpError &&
      e.body?.detail === "passive_liveness_unavailable"
    ) {
      toast.error(
        t(
          "Ce mode demande les modèles MiniFASNet.",
          "This mode needs the MiniFASNet models."
        )
      )
    } else {
      toast.error(e instanceof Error ? e.message : String(e))
    }
  }
  const save = () => {
    setBusy(true)
    api
      .updateSettings(patch)
      .then((r) =>
        done(
          r,
          t(
            "Réglages enregistrés : les nouvelles sessions les utilisent.",
            "Settings saved: new sessions use them."
          )
        )
      )
      .catch(fail)
      .finally(() => setBusy(false))
  }
  const reset = () => {
    setBusy(true)
    api
      .resetSettings()
      .then((r) =>
        done(
          r,
          t("Réglages de démarrage rétablis.", "Startup settings restored.")
        )
      )
      .catch(fail)
      .finally(() => setBusy(false))
  }

  const field = (
    key: "threshold" | "margin" | "passive_threshold" | "passive_frames",
    label: string,
    help: string,
    step: string
  ) => (
    <div className="space-y-1.5">
      <label htmlFor={`setting-${key}`} className="text-sm font-medium">
        {label}
      </label>
      <Input
        id={`setting-${key}`}
        inputMode="decimal"
        value={draft[key]}
        onChange={(e) => {
          setDraft({ ...draft, [key]: e.target.value })
          if (invalid === key) setInvalid(null)
        }}
        aria-invalid={invalid === key || Number.isNaN(num(draft[key]))}
        step={step}
        disabled={busy}
      />
      <p className="text-xs text-muted-foreground">
        {help} {t("Au démarrage :", "At startup:")}{" "}
        <span className="tabular-nums">
          {key === "passive_frames"
            ? report.startup[key]
            : fmt(report.startup[key])}
        </span>
      </p>
    </div>
  )

  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <SlidersHorizontalIcon className="size-4" />
          {t("Réglages", "Settings")}
        </CardTitle>
        <CardDescription>
          {t(
            "Les nouvelles sessions les utilisent tout de suite ; une session en cours garde les siens. Le modèle de reconnaissance se change au démarrage (réenrôlement).",
            "New sessions use them at once; a session in progress keeps its own. The recognition model changes at startup (re-enrolment)."
          )}
        </CardDescription>
        <CardAction>
          {report.saved ? (
            <Badge variant="secondary">{t("Modifiés", "Changed")}</Badge>
          ) : (
            <Badge variant="outline">
              {t("Valeurs de démarrage", "Startup values")}
            </Badge>
          )}
        </CardAction>
      </CardHeader>
      <CardContent className="space-y-5">
        <div className="grid gap-4 sm:grid-cols-2">
          {field(
            "threshold",
            t("Seuil de reconnaissance", "Recognition threshold"),
            t(
              "Similarité minimale pour accepter (0 à 1).",
              "Minimum similarity to accept (0 to 1)."
            ),
            "0.01"
          )}
          {field(
            "margin",
            t("Marge sur le 2e", "Lead over the 2nd"),
            t(
              "Écart minimal avec le deuxième candidat.",
              "Minimum gap to the second candidate."
            ),
            "0.01"
          )}
        </div>

        <div className="space-y-1.5">
          <span id="setting-liveness" className="text-sm font-medium">
            {t("Preuve de vivacité", "Liveness proof")}
          </span>
          <Select
            items={MODES.map((m) => ({
              value: m,
              label: LIVENESS[m].label[lang],
            }))}
            value={draft.liveness}
            onValueChange={(v) =>
              v && setDraft({ ...draft, liveness: v as LivenessMode })
            }
            disabled={busy}
          >
            <SelectTrigger
              className="w-full"
              aria-labelledby="setting-liveness"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent alignItemWithTrigger={false}>
              {MODES.map((m) => (
                <SelectItem
                  key={m}
                  value={m}
                  disabled={PASSIVE.includes(m) && !passiveAvailable}
                >
                  <span className="flex flex-col">
                    <span className="font-medium">
                      {LIVENESS[m].label[lang]}
                    </span>
                    <span className="text-xs whitespace-normal text-muted-foreground">
                      {LIVENESS[m].description[lang]}
                    </span>
                  </span>
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <p className="text-xs text-muted-foreground">
            {t("Au démarrage :", "At startup:")}{" "}
            {LIVENESS[report.startup.liveness].label[lang]}
            {!passiveAvailable &&
              t(
                " · Modèles MiniFASNet absents : modes passifs indisponibles.",
                " · MiniFASNet models missing: passive modes unavailable."
              )}
          </p>
        </div>

        <div className="grid gap-4 sm:grid-cols-2">
          {field(
            "passive_threshold",
            t("Seuil du score passif", "Passive score threshold"),
            t("Médiane à atteindre (0 à 1).", "Median to reach (0 to 1)."),
            "0.01"
          )}
          {field(
            "passive_frames",
            t("Images pour le score passif", "Frames for the passive score"),
            t(
              "Images de face dont la médiane décide (1 à 10).",
              "Frontal frames whose median decides (1 to 10)."
            ),
            "1"
          )}
        </div>

        <div className="space-y-1.5">
          <span id="setting-steps" className="text-sm font-medium">
            {t("Mouvements de tête du défi", "Head turns in the challenge")}
          </span>
          <ToggleGroup
            variant="outline"
            aria-labelledby="setting-steps"
            value={[String(draft.challenge_steps)]}
            onValueChange={(v) =>
              v[0] && setDraft({ ...draft, challenge_steps: Number(v[0]) })
            }
            disabled={busy}
          >
            <ToggleGroupItem value="1">1</ToggleGroupItem>
            <ToggleGroupItem value="2">2</ToggleGroupItem>
          </ToggleGroup>
          <p className="text-xs text-muted-foreground">
            {t("Au démarrage :", "At startup:")}{" "}
            {report.startup.challenge_steps}
          </p>
        </div>

        {invalid && (
          <p className="text-sm text-destructive">
            {t(
              "Valeur hors limites, rien n'a été changé.",
              "Value out of range, nothing was changed."
            )}
          </p>
        )}
        {!report.persistent && (
          <p className="text-sm text-muted-foreground">
            {t(
              "Galerie en mémoire : ces réglages seront perdus au redémarrage.",
              "In-memory gallery: these settings will be lost on restart."
            )}
          </p>
        )}
      </CardContent>
      <CardFooter className="flex flex-wrap justify-end gap-2">
        <Button
          variant="outline"
          onClick={reset}
          disabled={busy || !report.saved}
        >
          <RotateCcwIcon />
          {t("Valeurs de démarrage", "Startup values")}
        </Button>
        <Button onClick={save} disabled={busy || !changed}>
          <SaveIcon />
          {t("Enregistrer", "Save")}
        </Button>
      </CardFooter>
    </Card>
  )
}
