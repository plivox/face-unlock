import { useState } from "react"
import {
  CheckIcon,
  ChevronDownIcon,
  ChevronLeftIcon,
  ChevronRightIcon,
  ChevronUpIcon,
  CircleHelpIcon,
  CopyIcon,
  InfoIcon,
  RefreshCwIcon,
  ShieldCheckIcon,
  SmartphoneIcon,
  SparklesIcon,
  Trash2Icon,
  UserRoundIcon,
  XIcon,
} from "lucide-react"
import { toast } from "sonner"

import { cn } from "@/lib/utils"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover"
import {
  decodeAssertion,
  type Health,
  type Person,
  type Pose,
  type PoseState,
  type TrustReport,
} from "@/lib/api"
import {
  fmt,
  POSES,
  REASONS,
  stepsFor,
  TRUST_LEVELS,
  UPDATE_SKIPS,
} from "@/lib/labels"
import { useLang, useT, type T } from "@/lib/i18n"
import type { LiveView } from "@/hooks/use-live-session"
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@/components/ui/alert-dialog"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card"
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from "@/components/ui/collapsible"
import { Skeleton } from "@/components/ui/skeleton"
import type { LivenessMode, SessionMode } from "@/lib/api"

// --- Steps --------------------------------------------------------------------

export function StepBar({
  mode,
  liveness,
  view,
}: {
  mode: SessionMode
  liveness: LivenessMode
  view: LiveView
}) {
  const t = useT()
  const { lang } = useLang()
  const steps = stepsFor(mode, liveness)
  const finished = view.status === "done" && view.outcome?.type === "result"
  const failIdx = view.failedAt
    ? steps.findIndex(([k]) => k === view.failedAt)
    : -1
  const idx = view.phase ? steps.findIndex(([k]) => k === view.phase) : -1
  type StepState = "done" | "active" | "failed" | "pending" | "skipped"
  // The movement was not requested (trusted device, clear-cut passive score).
  const skipped = (i: number) =>
    finished && failIdx < 0 && steps[i][0] === "challenge" && !view.challenged
  const state = (i: number): StepState => {
    if (skipped(i)) return "skipped"
    if (failIdx >= 0)
      return i < failIdx ? "done" : i === failIdx ? "failed" : "pending"
    if (finished || i < idx) return "done"
    return i === idx ? "active" : "pending"
  }
  const current = failIdx >= 0 ? failIdx : finished ? steps.length - 1 : idx
  return (
    <div className="space-y-2">
      <ol className="flex items-center" aria-label={t("Étapes", "Steps")}>
        {steps.map(([key, label], i) => {
          const s = state(i)
          const last = i === steps.length - 1
          return (
            <li
              key={key}
              className={cn("flex min-w-0 items-center", !last && "flex-1")}
              aria-current={s === "active" ? "step" : undefined}
            >
              <span
                className={cn(
                  "grid size-7 shrink-0 place-items-center rounded-full border text-xs font-semibold tabular-nums transition-all duration-300",
                  s === "pending" && "bg-muted/60 text-muted-foreground",
                  s === "active" &&
                    "border-primary bg-primary text-primary-foreground ring-4 ring-primary/20",
                  s === "done" &&
                    "border-transparent bg-emerald-600 text-white",
                  s === "failed" &&
                    "border-transparent bg-destructive text-white ring-4 ring-destructive/20",
                  s === "skipped" &&
                    "border-dashed border-muted-foreground/50 text-muted-foreground"
                )}
              >
                {s === "skipped" ? (
                  "–"
                ) : s === "done" ? (
                  <CheckIcon className="size-3.5" strokeWidth={3} />
                ) : s === "failed" ? (
                  <XIcon className="size-3.5" strokeWidth={3} />
                ) : (
                  i + 1
                )}
              </span>
              <span
                className={cn(
                  "ml-2 flex min-w-0 flex-col text-sm leading-tight transition-colors max-md:hidden",
                  s === "pending" && "text-muted-foreground",
                  s === "active" && "font-medium",
                  s === "done" && "font-medium",
                  s === "failed" && "font-medium text-destructive",
                  s === "skipped" && "text-muted-foreground"
                )}
              >
                <span className="truncate">{label[lang]}</span>
                {s === "skipped" && (
                  <span className="text-xs">
                    {t("non requis", "not required")}
                  </span>
                )}
              </span>
              {!last &&
                (s === "skipped" || state(i + 1) === "skipped" ? (
                  <span className="mx-2 min-w-3 flex-1 border-t-2 border-dashed border-border" />
                ) : (
                  <span className="mx-2 h-0.5 min-w-3 flex-1 overflow-hidden rounded-full bg-border">
                    <span
                      className={cn(
                        "block h-full w-0 rounded-full bg-emerald-600 transition-[width] duration-500",
                        s === "done" && state(i + 1) !== "pending" && "w-full"
                      )}
                    />
                  </span>
                ))}
            </li>
          )
        })}
      </ol>
      {/* Small screen: only the numbers fit, so the current step is named. */}
      <p className="text-sm md:hidden" aria-hidden>
        {current >= 0 ? (
          <>
            <span className="text-muted-foreground">
              {t(
                `Étape ${current + 1} sur ${steps.length}`,
                `Step ${current + 1} of ${steps.length}`
              )}{" "}
              ·{" "}
            </span>
            <span
              className={cn("font-medium", failIdx >= 0 && "text-destructive")}
            >
              {steps[current][1][lang]}
            </span>
          </>
        ) : (
          <span className="text-muted-foreground">
            {t(`${steps.length} étapes :`, `${steps.length} steps:`)}{" "}
            {steps
              .map(([, l]) => l[lang])
              .join(", ")
              .toLowerCase()}
          </span>
        )}
      </p>
    </div>
  )
}

// --- Enrolment poses ----------------------------------------------------------------

const POSE_ICONS: Record<Pose, typeof ChevronLeftIcon> = {
  left: ChevronLeftIcon,
  right: ChevronRightIcon,
  up: ChevronUpIcon,
  down: ChevronDownIcon,
}

export function PoseChips({ poses }: { poses: PoseState[] }) {
  const t = useT()
  const { lang } = useLang()
  return (
    <ul
      className="flex flex-wrap justify-center gap-2"
      aria-label={t("Positions de l'enrôlement", "Enrolment positions")}
    >
      {poses.map(({ pose, status }) => {
        const Icon =
          status === "done"
            ? CheckIcon
            : status === "skipped"
              ? XIcon
              : POSE_ICONS[pose]
        return (
          <li
            key={pose}
            className={cn(
              "inline-flex items-center gap-1.5 rounded-full border bg-muted/50 py-1 pr-3 pl-1 text-sm text-muted-foreground transition-all",
              status === "active" &&
                "border-primary text-foreground ring-3 ring-primary/20",
              status === "done" &&
                "border-emerald-500/60 bg-emerald-500/10 text-emerald-700 dark:text-emerald-400",
              status === "skipped" && "line-through opacity-55"
            )}
          >
            <span
              className={cn(
                "grid size-5.5 place-items-center rounded-full bg-background",
                status === "active" && "bg-primary text-primary-foreground",
                status === "done" && "bg-emerald-600 text-white"
              )}
            >
              <Icon className="size-3.5" strokeWidth={2.4} />
            </span>
            {POSES[pose].label[lang]}
          </li>
        )
      })}
    </ul>
  )
}

// --- Result ---------------------------------------------------------------------

/** Bar for a score from 0 to 1, with the threshold marked and named below. */
function ScoreBar({ value, threshold }: { value: number; threshold?: number }) {
  const t = useT()
  const pct = Math.max(0, Math.min(1, value)) * 100
  const ok = threshold == null || value >= threshold
  return (
    <div>
      <div className="relative mt-2 h-2 rounded-full bg-muted">
        <div
          className={cn(
            "absolute inset-y-0 left-0 rounded-full",
            ok ? "bg-emerald-500" : "bg-red-500"
          )}
          style={{ width: `${pct}%` }}
        />
        {threshold != null && (
          <div
            className="absolute -inset-y-1 w-0.5 -translate-x-1/2 rounded bg-foreground"
            style={{ left: `${threshold * 100}%` }}
          />
        )}
      </div>
      <div className="relative mt-1.5 h-4 text-xs text-muted-foreground tabular-nums">
        <span className="absolute left-0">0</span>
        {threshold != null && (
          <span
            className="absolute -translate-x-1/2 whitespace-nowrap"
            style={{ left: `${threshold * 100}%` }}
          >
            {t("seuil", "threshold")} {fmt(threshold)}
          </span>
        )}
        <span className="absolute right-0">1</span>
      </div>
    </div>
  )
}

function ScoreTile({ label, value }: { label: string; value: number }) {
  return (
    <div className="rounded-lg border bg-muted/20 px-3 py-2">
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className="font-semibold tabular-nums">{fmt(value)}</div>
    </div>
  )
}

export function ResultCard({
  view,
  threshold,
  className,
}: {
  view: LiveView
  threshold?: number
  className?: string
}) {
  const t = useT()
  const { lang } = useLang()
  const o = view.outcome
  const running = view.status === "connecting" || view.status === "running"
  const meta = view.frames
    ? t(
        `${view.frames} images · ${Math.round(view.ms / view.frames)} ms par image`,
        `${view.frames} ${view.frames === 1 ? "frame" : "frames"} · ${Math.round(view.ms / view.frames)} ms per frame`
      )
    : null
  let tone: "ok" | "bad" | null = null
  let title = t("Aucune session", "No session")
  let status = t("Le résultat s'affichera ici.", "The result will appear here.")
  let detail: string | null = null
  if (running) {
    title =
      view.mode === "enroll"
        ? t("Enrôlement en cours", "Enrolment in progress")
        : t("Identification en cours", "Identification in progress")
    status = view.ready
      ? view.ready.device?.passive_first
        ? t(
            "Appareil de confiance : score passif d'abord",
            "Trusted device: passive score first"
          )
        : view.ready.device?.spot_check
          ? t("Contrôle surprise : mouvement de tête", "Spot check: head turn")
          : `Site ${view.ready.site}`
      : t("Connexion…", "Connecting…")
  } else if (o?.type === "error") {
    tone = "bad"
    title = t("Session refusée", "Session refused")
    status = o.detail
  } else if (o?.status === "accepted") {
    tone = "ok"
    title = o.person.name
    status = t("Reconnu·e", "Recognised")
  } else if (o?.status === "enrolled") {
    tone = "ok"
    title = o.person.name
    status = t("Enrôlé·e", "Enrolled")
    const poses = o.poses
      .map((p) => POSES[p].label[lang].toLowerCase())
      .join(", ")
    detail = t(
      `${o.templates} empreintes : de face${poses ? `, ${poses}` : ""}.`,
      `${o.templates} ${o.templates === 1 ? "template" : "templates"}: frontal${poses ? `, ${poses}` : ""}.`
    )
  } else if (o?.status === "rejected") {
    tone = "bad"
    title = REASONS[o.reason]?.[lang] ?? t("Refusé", "Refused")
    status = t("Refusé", "Refused")
    detail = o.text
  }
  const Icon =
    tone === "ok" ? CheckIcon : tone === "bad" ? XIcon : UserRoundIcon

  // Without a result (waiting or in progress), centre within the available height.
  const empty = !o
  return (
    <Card size="sm" className={className}>
      <CardHeader>
        <CardTitle>{t("Résultat", "Result")}</CardTitle>
        {meta && !running && (
          <CardAction className="text-xs text-muted-foreground tabular-nums">
            {meta}
          </CardAction>
        )}
      </CardHeader>
      <CardContent
        className={cn(
          "space-y-4",
          empty && "flex flex-1 flex-col items-center justify-center py-6"
        )}
      >
        <div
          className={cn(
            "flex items-center gap-3",
            empty && "flex-col text-center"
          )}
        >
          <div
            className={cn(
              "grid size-11 shrink-0 place-items-center rounded-xl bg-muted",
              empty && "size-16 rounded-2xl",
              running && "animate-pulse",
              tone === "ok" &&
                "bg-emerald-500/15 text-emerald-600 dark:text-emerald-400",
              tone === "bad" && "bg-destructive/10 text-destructive"
            )}
          >
            <Icon className={empty ? "size-7" : "size-5"} />
          </div>
          <div className="min-w-0">
            <div className="truncate font-semibold">{title}</div>
            <div
              className={cn(
                "text-sm",
                tone === "ok" && "text-emerald-600 dark:text-emerald-400",
                tone === "bad" && "text-destructive",
                !tone && "text-muted-foreground"
              )}
            >
              {status}
            </div>
          </div>
        </div>
        {detail && <p className="text-sm text-muted-foreground">{detail}</p>}
        {o?.type === "result" && o.status === "accepted" && (
          <>
            <div>
              <div className="flex items-baseline justify-between gap-2">
                <span className="text-sm text-muted-foreground">
                  {t("Score de correspondance", "Match score")}
                </span>
                <span className="text-3xl font-semibold tracking-tight tabular-nums">
                  {fmt(o.score)}
                </span>
              </div>
              <ScoreBar value={o.score} threshold={threshold} />
            </div>
            <div className="grid grid-cols-2 gap-2">
              <ScoreTile
                label={t("Avant le défi", "Before the challenge")}
                value={o.before_score}
              />
              <ScoreTile
                label={t("Après le défi", "After the challenge")}
                value={o.after_score}
              />
            </div>
            {o.second_score != null && (
              <p className="text-xs text-muted-foreground">
                {t("Deuxième candidat :", "Runner-up:")} {fmt(o.second_score)}
              </p>
            )}
            <div className="space-y-2.5 border-t pt-3">
              <TrustNote
                report={o.trust ?? null}
                passiveFirst={!!o.passive_first}
                spotCheck={!!o.spot_check}
              />
              {o.template_update && (
                <TemplateUpdateNote update={o.template_update} />
              )}
            </div>
          </>
        )}
      </CardContent>
    </Card>
  )
}

function Note({
  icon: Icon,
  tone,
  children,
}: {
  icon: typeof InfoIcon
  tone?: "blue" | "green"
  children: React.ReactNode
}) {
  return (
    <div
      className={cn(
        "flex gap-2 text-sm",
        tone === "blue" && "text-sky-600 dark:text-sky-400",
        tone === "green" && "text-emerald-600 dark:text-emerald-400",
        !tone && "text-muted-foreground"
      )}
    >
      <Icon className="mt-0.5 size-4 shrink-0" />
      <span>{children}</span>
    </div>
  )
}

function TrustNote({
  report,
  passiveFirst,
  spotCheck,
}: {
  report: TrustReport | null
  passiveFirst: boolean
  spotCheck: boolean
}) {
  const t = useT()
  let text: string
  if (!report) {
    text = t(
      "Appareil non prouvé (pas de clé) : il ne gagne pas de confiance.",
      "Unproven device (no key): it does not gain trust."
    )
  } else if (passiveFirst) {
    text = t(
      "Appareil de confiance : vérifié par le score passif d'abord.",
      "Trusted device: checked by the passive score first."
    )
  } else if (report.level === "trusted") {
    text =
      report.before === "trusted"
        ? spotCheck
          ? t(
              "Appareil de confiance : contrôle surprise avec mouvement de tête.",
              "Trusted device: spot check with a head turn."
            )
          : t("Appareil de confiance.", "Trusted device.")
        : t(
            "Cet appareil devient de confiance : la prochaine fois, score passif d'abord.",
            "This device is now trusted: next time, passive score first."
          )
  } else {
    const level = TRUST_LEVELS[report.level].label
    text = t(
      `Appareil ${level.fr.toLowerCase()} : ${report.successes}/${report.needed_successes} réussites, ${report.days}/${report.needed_days} jour${report.needed_days > 1 ? "s" : ""} avant la confiance.`,
      `${level.en} device: ${report.successes}/${report.needed_successes} successes, ${report.days}/${report.needed_days} ${report.needed_days === 1 ? "day" : "days"} before trust.`
    )
  }
  return (
    <Note
      icon={ShieldCheckIcon}
      tone={report?.level === "trusted" ? "blue" : undefined}
    >
      {text}
    </Note>
  )
}

function TemplateUpdateNote({
  update,
}: {
  update: NonNullable<
    Extract<LiveView["outcome"], { status: "accepted" }>["template_update"]
  >
}) {
  const t = useT()
  const { lang } = useLang()
  return update.status === "added" ? (
    <Note icon={SparklesIcon} tone="green">
      {t(
        `Profil mis à jour : empreinte ajoutée (${update.recent} récente${update.recent > 1 ? "s" : ""}${update.replaced ? ", la plus ancienne remplacée" : ""}), ressemblance ${fmt(update.anchor)} avec l'enrôlement.`,
        `Profile updated: template added (${update.recent} recent${update.replaced ? ", oldest replaced" : ""}), similarity ${fmt(update.anchor)} to the enrolment.`
      )}
    </Note>
  ) : (
    <Note icon={InfoIcon}>
      {t("Profil inchangé :", "Profile unchanged:")}{" "}
      {UPDATE_SKIPS[update.reason]?.[lang] ?? update.reason}.
    </Note>
  )
}

// --- Enrolled people --------------------------------------------------------------

const LEVEL_TONE: Record<string, string> = {
  new: "text-sky-600 dark:text-sky-400",
  known: "text-amber-600 dark:text-amber-400",
  trusted: "text-emerald-600 dark:text-emerald-400",
}

interface PeopleCardProps {
  site: string
  people: Person[] | null
  onClear: () => Promise<void>
  onForgetRecent: (person: Person) => Promise<void>
  onRevokeTrust: (person: Person, keyId: string) => Promise<void>
  /** Deletes the person, their templates and their devices. */
  onDelete: (person: Person) => Promise<void>
  disabled: boolean
  /** Gallery stored in a database. */
  persistent?: boolean
  /** List unavailable (missing administrator token…). */
  error?: string | null
}

/** Button that asks for confirmation before a destructive action. */
function Confirm({
  trigger,
  title,
  description,
  action,
  onConfirm,
}: {
  trigger: React.ReactElement
  title: string
  description: string
  action: string
  onConfirm: () => void
}) {
  const t = useT()
  return (
    <AlertDialog>
      <AlertDialogTrigger render={trigger} />
      <AlertDialogContent size="sm">
        <AlertDialogHeader>
          <AlertDialogTitle>{title}</AlertDialogTitle>
          <AlertDialogDescription>{description}</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{t("Annuler", "Cancel")}</AlertDialogCancel>
          <AlertDialogAction variant="destructive" onClick={onConfirm}>
            {action}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}

export function PeopleCard({
  site,
  people,
  onClear,
  onForgetRecent,
  onRevokeTrust,
  onDelete,
  disabled,
  persistent,
  error,
}: PeopleCardProps) {
  const t = useT()
  const { lang } = useLang()
  return (
    <Card size="sm">
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          {t("Enrôlés sur ce site", "Enrolled on this site")}
          {people && (
            <Badge variant="secondary" className="tabular-nums">
              {people.length}
            </Badge>
          )}
        </CardTitle>
        <CardDescription>
          {persistent
            ? t(
                "Enregistrés par le service, même après un redémarrage.",
                "Stored by the service, even after a restart."
              )
            : t(
                "En mémoire jusqu'au redémarrage du service.",
                "In memory until the service restarts."
              )}
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        {people == null ? (
          <div className="space-y-2">
            <Skeleton className="h-16" />
            <Skeleton className="h-16" />
          </div>
        ) : error ? (
          <p className="text-sm text-muted-foreground">{error}</p>
        ) : people.length === 0 ? (
          <p className="text-sm text-muted-foreground">
            {t(
              "Personne pour l'instant. Commencez par « S'enrôler ».",
              'Nobody yet. Start with "Enrol".'
            )}
          </p>
        ) : (
          <ul className="space-y-2">
            {people.map((p) => (
              <li key={p.person_id} className="rounded-lg border bg-muted/20">
                <div className="flex items-center gap-3 p-3">
                  <span className="grid size-10 shrink-0 place-items-center rounded-full bg-muted font-semibold">
                    {p.name.slice(0, 1).toUpperCase()}
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="truncate font-medium">{p.name}</div>
                    <div className="text-sm text-muted-foreground">
                      {t(
                        `${p.templates} empreinte${p.templates > 1 ? "s" : ""}`,
                        `${p.templates} ${p.templates === 1 ? "template" : "templates"}`
                      )}
                      {p.recent > 0 &&
                        t(
                          ` + ${p.recent} récente${p.recent > 1 ? "s" : ""}`,
                          ` + ${p.recent} recent`
                        )}{" "}
                      · <code className="font-mono text-xs">{p.person_id}</code>
                    </div>
                  </div>
                  {p.recent > 0 && (
                    <Button
                      variant="outline"
                      size="sm"
                      title={t(
                        "Effacer les empreintes récentes (l'enrôlement reste)",
                        "Clear the recent templates (the enrolment stays)"
                      )}
                      disabled={disabled}
                      onClick={() => onForgetRecent(p)}
                    >
                      {t("Réinitialiser", "Reset")}
                    </Button>
                  )}
                  <Confirm
                    trigger={
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label={t(
                          `Supprimer ${p.name}`,
                          `Delete ${p.name}`
                        )}
                        title={t(
                          "Supprimer cette personne",
                          "Delete this person"
                        )}
                        disabled={disabled}
                      >
                        <Trash2Icon />
                      </Button>
                    }
                    title={t(`Supprimer ${p.name} ?`, `Delete ${p.name}?`)}
                    description={t(
                      `Ses empreintes (${p.templates + p.recent}) et ses appareils (${p.devices?.length ?? 0}) seront effacés. Il faudra l'enrôler à nouveau.`,
                      `Their templates (${p.templates + p.recent}) and devices (${p.devices?.length ?? 0}) will be erased. They will have to enrol again.`
                    )}
                    action={t("Supprimer", "Delete")}
                    onConfirm={() => onDelete(p)}
                  />
                </div>
                {!!p.devices?.length && (
                  <ul
                    className="divide-y border-t"
                    aria-label={t(
                      `Appareils de ${p.name}`,
                      `Devices of ${p.name}`
                    )}
                  >
                    {p.devices.map((d) => (
                      <li
                        key={d.key_id}
                        className="flex items-center gap-2 px-3 py-2 text-sm"
                      >
                        <SmartphoneIcon className="size-4 shrink-0 text-muted-foreground" />
                        <code className="font-mono text-xs whitespace-nowrap">
                          {d.key_id}
                        </code>
                        <span
                          className={cn(
                            "text-xs font-medium whitespace-nowrap",
                            LEVEL_TONE[d.level]
                          )}
                          title={TRUST_LEVELS[d.level].description[lang]}
                        >
                          {TRUST_LEVELS[d.level].label[lang]}
                        </span>
                        <span className="truncate text-xs text-muted-foreground">
                          {t(
                            `${d.successes} réussite${d.successes > 1 ? "s" : ""}`,
                            `${d.successes} ${d.successes === 1 ? "success" : "successes"}`
                          )}
                          {d.passive_successes > 0 &&
                            t(
                              ` · ${d.passive_successes} sans geste`,
                              ` · ${d.passive_successes} without gesture`
                            )}
                        </span>
                        <span className="flex-1" />
                        <Button
                          variant="ghost"
                          size="icon-xs"
                          aria-label={t(
                            `Retirer la confiance de ${d.key_id}`,
                            `Withdraw trust from ${d.key_id}`
                          )}
                          title={t(
                            "Retirer la confiance (retour au niveau Nouveau)",
                            "Withdraw trust (back to the New level)"
                          )}
                          disabled={disabled}
                          onClick={() => onRevokeTrust(p, d.key_id)}
                        >
                          <XIcon />
                        </Button>
                      </li>
                    ))}
                  </ul>
                )}
              </li>
            ))}
          </ul>
        )}
        {!!people?.length && (
          <Confirm
            trigger={
              <Button
                variant="outline"
                size="sm"
                className="text-destructive hover:text-destructive"
                disabled={disabled}
              >
                <Trash2Icon /> {t("Tout supprimer", "Delete all")}
              </Button>
            }
            title={t(
              `Vider le site « ${site} » ?`,
              `Clear the site "${site}"?`
            )}
            description={t(
              `Les ${people.length} personnes enrôlées, leurs empreintes et leurs appareils seront effacés. Il faudra les enrôler à nouveau.`,
              `The ${people.length} enrolled ${people.length === 1 ? "person" : "people"}, their templates and their devices will be erased. They will have to enrol again.`
            )}
            action={t("Vider", "Clear")}
            onConfirm={() => onClear()}
          />
        )}
      </CardContent>
    </Card>
  )
}

// --- Technical details --------------------------------------------------------------

function YawGauge({ yaw }: { yaw: number | null | undefined }) {
  const t = useT()
  const pos = yaw == null ? 50 : 50 + Math.max(-1, Math.min(1, yaw / 0.6)) * 50
  return (
    <div>
      <div className="relative my-2 h-2 rounded-full bg-muted">
        <div className="absolute inset-y-0 right-[37.5%] left-[37.5%] bg-emerald-500/40" />
        {[25, 75].map((l) => (
          <div
            key={l}
            className="absolute -top-1 h-4 w-px bg-border"
            style={{ left: `${l}%` }}
          />
        ))}
        <div
          className={cn(
            "absolute -top-1 size-4 -translate-x-1/2 rounded-full border-2 border-card bg-foreground transition-[left] duration-100",
            yaw == null && "opacity-30"
          )}
          style={{ left: `${pos}%` }}
        />
      </div>
      <div className="flex justify-between text-xs text-muted-foreground">
        <span>{t("← sa droite", "← their right")}</span>
        <span>{t("de face", "frontal")}</span>
        <span>{t("sa gauche →", "their left →")}</span>
      </div>
    </div>
  )
}

const PHASE_LABEL: Record<string, T> = {
  framing: { fr: "Cadrage", en: "Framing" },
  before: { fr: "Vérification", en: "Check" },
  challenge: { fr: "Mouvement", en: "Movement" },
  after: { fr: "Confirmation", en: "Confirmation" },
  poses: { fr: "Cercle", en: "Circle" },
}

function Tile({
  title,
  children,
}: {
  title: string
  children: React.ReactNode
}) {
  return (
    <section className="rounded-lg border bg-muted/20 p-4">
      <h3 className="mb-3 text-xs font-semibold tracking-wider text-muted-foreground uppercase">
        {title}
      </h3>
      {children}
    </section>
  )
}

function Rows({ rows }: { rows: [string, React.ReactNode][] }) {
  return (
    <dl className="space-y-2 text-sm">
      {rows.map(([k, v]) => (
        <div key={k} className="flex items-baseline justify-between gap-3">
          <dt className="text-muted-foreground">{k}</dt>
          <dd className="text-right font-medium tabular-nums">{v}</dd>
        </div>
      ))}
    </dl>
  )
}

export function TechCard({
  view,
  health,
  device,
  onRenewDevice,
  disabled,
}: {
  view: LiveView
  health: Health | null
  device: string
  onRenewDevice: () => void
  disabled: boolean
}) {
  const t = useT()
  const { lang } = useLang()
  const [open, setOpen] = useState(true)
  const f = view.frame
  const p = f?.progress
  const assertion =
    view.outcome?.type === "result" && view.outcome.status === "accepted"
      ? view.outcome.assertion
      : null
  const claims = assertion ? decodeAssertion(assertion) : null
  const keyId = view.ready?.device?.key_id
  const step =
    view.status === "done"
      ? t("Terminée", "Finished")
      : view.status === "connecting"
        ? t("Connexion", "Connecting")
        : view.status === "running" && view.phase
          ? (PHASE_LABEL[view.phase]?.[lang] ?? view.phase)
          : "—"
  const badges = health
    ? [
        t(`clé ${health.key_id}`, `key ${health.key_id}`),
        health.engine,
        health.engine === "onnxruntime"
          ? `${health.workers} × ${health.threads_per_worker} threads`
          : t(
              `${health.workers} travailleurs`,
              `${health.workers} ${health.workers === 1 ? "worker" : "workers"}`
            ),
        t(`marge ${fmt(health.margin)}`, `margin ${fmt(health.margin)}`),
      ]
    : []
  const badgeList = (items: string[]) => (
    <div className="flex flex-wrap gap-1.5">
      {items.map((b) => (
        <Badge key={b} variant="outline" className="font-mono">
          {b}
        </Badge>
      ))}
    </div>
  )

  return (
    <Collapsible
      open={open}
      onOpenChange={setOpen}
      className="rounded-xl bg-card text-sm ring-1 ring-foreground/10 lg:col-span-2"
    >
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2 px-4 py-3">
        <CollapsibleTrigger className="group flex items-center gap-2 font-semibold">
          <ChevronDownIcon className="size-4 text-muted-foreground transition-transform group-data-[panel-open]:rotate-180" />
          {t("Détails techniques", "Technical details")}
        </CollapsibleTrigger>
        <Popover>
          <PopoverTrigger
            render={
              <Button
                variant="ghost"
                size="icon-xs"
                className="-ml-2 rounded-full text-muted-foreground"
                aria-label={t("Où vont les images", "Where frames go")}
              />
            }
          >
            <CircleHelpIcon />
          </PopoverTrigger>
          <PopoverContent align="start" className="w-80 text-muted-foreground">
            {t(
              "Les images ne vont qu'à ce service. Avec « Mouvement » ou « Témoin », seul le mouvement de tête décide : une vidéo préparée peut encore passer. Le score passif décide en « Auto », « Passive » et « Les deux », sur la médiane de " +
                (health?.passive_frames ?? 3) +
                " images.",
              'Frames go only to this service. With "Movement" or "Shadow", only the head turn decides: a prepared video can still get through. The passive score decides in "Auto", "Passive" and "Both", on the median of ' +
                (health?.passive_frames ?? 3) +
                " frames."
            )}
          </PopoverContent>
        </Popover>
        <div className="flex-1" />
        {!open &&
          badgeList([t(`appareil ${device}`, `device ${device}`), ...badges])}
      </div>
      <CollapsibleContent className="grid gap-3 px-4 pb-4 lg:grid-cols-2">
        <div className="grid gap-3 sm:grid-cols-2">
          <Tile title={t("Vivacité", "Liveness")}>
            <Rows
              rows={[
                [
                  t("Vivacité passive", "Passive liveness"),
                  fmt(f?.liveness, 3),
                ],
                [
                  t("Médiane de face", "Frontal median"),
                  p?.passive_median != null ? (
                    <>
                      {fmt(p.passive_median, 3)}{" "}
                      <span className="font-normal text-muted-foreground">
                        (min {fmt(p.passive_min, 3)})
                      </span>
                    </>
                  ) : (
                    <span className="font-normal text-muted-foreground">
                      {t("non mesurée", "not measured")}
                    </span>
                  ),
                ],
                [
                  t("Médiane en rotation", "Turning median"),
                  p?.passive_turn != null ? (
                    fmt(p.passive_turn, 3)
                  ) : (
                    <span className="font-normal text-muted-foreground">
                      {t("non mesurée", "not measured")}
                    </span>
                  ),
                ],
                [
                  t("Écart à la référence", "Deviation from reference"),
                  p?.turn != null && p?.tilt != null ? (
                    `${fmt(p.turn)} / ${fmt(p.tilt)}`
                  ) : (
                    <span className="font-normal text-muted-foreground">
                      {t("non mesuré", "not measured")}
                    </span>
                  ),
                ],
              ]}
            />
          </Tile>
          <Tile title={t("Pose de la tête", "Head pose")}>
            <Rows
              rows={[
                [
                  t("Lacet / tangage", "Yaw / pitch"),
                  f?.yaw != null ? `${fmt(f.yaw)} / ${fmt(f.pitch)}` : "—",
                ],
              ]}
            />
            <div className="mt-3">
              <YawGauge yaw={f?.yaw} />
            </div>
          </Tile>
          <Tile title="Session">
            <Rows
              rows={[
                [t("Étape", "Step"), step],
                [
                  t("Visages · qualité", "Faces · quality"),
                  f
                    ? `${f.faces ?? 0} · ${f.quality ? (f.quality.ok ? "ok" : f.quality.issues.join(", ")) : "—"}`
                    : "—",
                ],
                [t("Images analysées", "Frames analysed"), view.frames],
                [
                  t("Analyse serveur", "Server analysis"),
                  f?.ms != null
                    ? `${fmt(f.ms, 1)} ms`
                    : f?.busy
                      ? t("occupé", "busy")
                      : "—",
                ],
              ]}
            />
          </Tile>
          <Tile title={t("Appareil", "Device")}>
            <div className="flex items-center justify-between gap-2">
              <code className="font-mono text-xs whitespace-nowrap">
                {device}
              </code>
              <Button
                variant="outline"
                size="xs"
                onClick={onRenewDevice}
                disabled={disabled}
                title={t(
                  "Simule un autre téléphone (nouvelle clé) : utile après un blocage",
                  "Simulates another phone (new key): useful after a lockout"
                )}
              >
                <RefreshCwIcon /> {t("Nouvel appareil", "New device")}
              </Button>
            </div>
            <div className="mt-3 flex items-baseline justify-between gap-2 text-sm">
              <span className="text-muted-foreground">
                {t("Clé prouvée", "Proven key")}
              </span>
              <code className="font-mono text-xs">
                {keyId ?? t("à l'identification", "on identification")}
              </code>
            </div>
            <div className="mt-3">{badgeList(badges)}</div>
          </Tile>
        </div>
        <section className="flex flex-col gap-3 rounded-lg border bg-muted/20 p-4">
          <div className="flex items-center justify-between">
            <h3 className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">
              {t("Assertion signée", "Signed assertion")}
            </h3>
            <Button
              variant="outline"
              size="xs"
              disabled={!assertion}
              onClick={() =>
                assertion &&
                navigator.clipboard
                  .writeText(assertion)
                  .then(() =>
                    toast.success(t("Assertion copiée", "Assertion copied"))
                  )
              }
            >
              <CopyIcon /> {t("Copier", "Copy")}
            </Button>
          </div>
          <pre className="max-h-72 min-h-24 overflow-auto rounded-md border bg-background/40 p-3 font-mono text-xs leading-relaxed break-all whitespace-pre-wrap lg:max-h-none lg:flex-[1_1_0px]">
            {claims ? JSON.stringify(claims, null, 1) : "—"}
          </pre>
        </section>
      </CollapsibleContent>
    </Collapsible>
  )
}
