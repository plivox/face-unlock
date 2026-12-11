import { useCallback, useEffect, useState } from "react"
import { LockIcon, RefreshCwIcon } from "lucide-react"

import {
  ADMIN_TOKEN_KEY,
  api,
  HttpError,
  type HistogramData,
  type Stats,
} from "@/lib/api"
import { useLang, useT } from "@/lib/i18n"
import { fmt, LIVENESS, minutes, OUTCOMES, SECURITY_EVENTS } from "@/lib/labels"
import { AdminTokenCard } from "@/components/admin-token"
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert"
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
import { Skeleton } from "@/components/ui/skeleton"
import { cn } from "@/lib/utils"
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table"
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip"

const TOKEN_KEY = ADMIN_TOKEN_KEY
const REFRESH_MS = 5000

export function Monitoring({ active }: { active: boolean }) {
  const t = useT()
  const { lang } = useLang()
  const [stats, setStats] = useState<Stats | null>(null)
  const [error, setError] = useState<"token" | "closed" | string | null>(null)
  const [token, setToken] = useState(
    () => sessionStorage.getItem(TOKEN_KEY) ?? ""
  )
  const [loading, setLoading] = useState(false)

  const load = useCallback(
    () =>
      api
        .stats(token || undefined)
        .then((s) => {
          setStats(s)
          setError(null)
        })
        .catch((e) => {
          if (e instanceof HttpError && e.status === 401) setError("token")
          else if (e instanceof HttpError && e.status === 404)
            setError("closed")
          else setError(e instanceof Error ? e.message : String(e))
        }),
    [token]
  )
  const refresh = () => {
    setLoading(true)
    load().finally(() => setLoading(false))
  }

  useEffect(() => {
    if (!active) return
    load()
    const timer = setInterval(load, REFRESH_MS)
    return () => clearInterval(timer)
  }, [active, load])

  if (error === "token") {
    return <AdminTokenCard onSaved={setToken} />
  }
  if (error === "closed") {
    return (
      <Alert className="mx-auto max-w-lg">
        <LockIcon />
        <AlertTitle>{t("Surveillance fermée", "Monitoring closed")}</AlertTitle>
        <AlertDescription>
          {t(
            "Hors démo, définissez FACE_UNLOCK_ADMIN_TOKEN pour ouvrir /v1/stats et /metrics.",
            "Outside the demo, set FACE_UNLOCK_ADMIN_TOKEN to open /v1/stats and /metrics."
          )}
        </AlertDescription>
      </Alert>
    )
  }
  if (!stats) {
    return (
      <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
        {Array.from({ length: 4 }, (_, i) => (
          <Skeleton key={i} className="h-24 rounded-xl" />
        ))}
      </div>
    )
  }

  const identify = stats.sessions.filter((s) => s.mode === "identify")
  const total = identify.reduce((n, s) => n + s.count, 0)
  const accepted = identify
    .filter((s) => s.outcome === "accepted")
    .reduce((n, s) => n + s.count, 0)
  const spoof = stats.security_events.spoof_suspected ?? 0
  const outcomes = Object.entries(
    identify.reduce<Record<string, number>>(
      (acc, s) => ({ ...acc, [s.outcome]: (acc[s.outcome] ?? 0) + s.count }),
      {}
    )
  ).sort((a, b) => b[1] - a[1])

  const devices = stats.devices.length
  const maxDevice = stats.limits.max_device_failures || "∞"
  const maxPerson = stats.limits.max_person_failures || "∞"
  const period = minutes(stats.limits.window_s)
  const maxOutcome = Math.max(1, ...outcomes.map(([, n]) => n))

  return (
    <div className="space-y-4">
      {error && (
        <Alert variant="destructive">
          <AlertTitle>
            {t("Actualisation impossible", "Could not refresh")}
          </AlertTitle>
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <h2 className="mr-1 text-2xl font-semibold tracking-tight">
          {t("Surveillance", "Monitoring")}
        </h2>
        <Badge variant="outline">
          {t("Vivacité :", "Liveness:")}{" "}
          {LIVENESS[stats.liveness]?.label[lang] ?? stats.liveness}
        </Badge>
        <Badge variant="outline">
          {t("Seuil passif", "Passive threshold")}{" "}
          {fmt(stats.passive_threshold)}
        </Badge>
        <Badge variant="outline">
          {t(
            `Limite : ${maxDevice} par appareil, ${maxPerson} par personne, sur ${period}`,
            `Limit: ${maxDevice} per device, ${maxPerson} per person, over ${period}`
          )}
        </Badge>
        <span className="flex-1" />
        <Button variant="outline" onClick={refresh} disabled={loading}>
          <RefreshCwIcon className={loading ? "animate-spin" : ""} />{" "}
          {t("Actualiser", "Refresh")}
        </Button>
      </div>

      <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
        <Kpi
          label={t("Identifications", "Identifications")}
          value={total}
          hint={t(
            `${devices} appareil${devices > 1 ? "s" : ""}`,
            `${devices} device${devices === 1 ? "" : "s"}`
          )}
        />
        <Kpi
          label={t("Acceptées", "Accepted")}
          value={
            total
              ? t(
                  `${Math.round((accepted / total) * 100)} %`,
                  `${Math.round((accepted / total) * 100)}%`
                )
              : "—"
          }
          hint={t(`${accepted} sur ${total}`, `${accepted} of ${total}`)}
        />
        <Kpi
          label={t("Images suspectes", "Suspicious frames")}
          value={spoof}
          hint={
            spoof
              ? t(
                  `${spoof} session${spoof > 1 ? "s" : ""} refusée${spoof > 1 ? "s" : ""}`,
                  `${spoof} session${spoof === 1 ? "" : "s"} refused`
                )
              : t("Aucune image suspecte", "No suspicious frames")
          }
          tone={spoof ? "bad" : undefined}
        />
        <Kpi
          label={t("Blocages en cours", "Active lockouts")}
          value={stats.blocked.length}
          hint={t(
            "Après trop d'échecs, seul le code PIN reste possible jusqu'à la fin du délai.",
            "After too many failures, only the PIN code works until the lockout ends."
          )}
          tone={stats.blocked.length ? "bad" : undefined}
        />
      </div>

      <Card>
        <CardHeader>
          <CardTitle>
            {t("Score passif par session", "Passive score per session")}
          </CardTitle>
          <CardAction className="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-muted-foreground max-md:hidden">
            <span className="flex items-center gap-1.5">
              <span className="size-2.5 rounded-[3px] bg-blue-500" />{" "}
              {t("au-dessus du seuil", "above the threshold")}
            </span>
            <span className="flex items-center gap-1.5">
              <span className="size-2.5 rounded-[3px] bg-blue-500/35" />{" "}
              {t("au-dessous", "below")}
            </span>
            <span className="flex items-center gap-1.5">
              <span className="h-3 border-l-2 border-dashed border-amber-400" />{" "}
              {t("seuil", "threshold")} {fmt(stats.passive_threshold)}
            </span>
            <span>
              {t(
                "Les tranches ne sont pas de même largeur.",
                "The bins are not all the same width."
              )}
            </span>
          </CardAction>
        </CardHeader>
        <CardContent className="grid gap-4 lg:grid-cols-2">
          <ScorePanel
            title={t("Vrais visages", "Real faces")}
            description={t(
              "Médiane par session acceptée. En mode Témoin, c'est la distribution qui sert à fixer le seuil sur les vrais téléphones.",
              "Median per accepted session. In Shadow mode, this is the distribution used to set the threshold on real phones."
            )}
            buckets={stats.passive_scores.buckets}
            front={stats.passive_scores.front.accepted}
            turn={stats.passive_scores.turn.accepted}
            threshold={stats.passive_threshold}
          />
          <ScorePanel
            title={t("Autres sessions", "Other sessions")}
            description={t(
              "Refus, interruptions et attaques : on espère les voir à gauche du seuil.",
              "Rejections, interruptions and attacks: ideally they sit left of the threshold."
            )}
            buckets={stats.passive_scores.buckets}
            front={stats.passive_scores.front.not_accepted}
            turn={stats.passive_scores.turn.not_accepted}
            threshold={stats.passive_threshold}
          />
        </CardContent>
      </Card>

      <div className="grid gap-4 lg:grid-cols-2">
        <Card>
          <CardHeader>
            <CardTitle>
              {t("Résultats des identifications", "Identification results")}
            </CardTitle>
          </CardHeader>
          <CardContent>
            {outcomes.length ? (
              <ul className="space-y-3">
                {outcomes.map(([k, n]) => (
                  <li key={k} className="space-y-1.5">
                    <div className="flex items-center gap-2 text-sm">
                      <span
                        className={cn("size-2 rounded-full", outcomeColor(k))}
                      />
                      <span className="flex-1">{OUTCOMES[k]?.[lang] ?? k}</span>
                      <span className="font-medium tabular-nums">{n}</span>
                    </div>
                    <div className="h-1.5 overflow-hidden rounded-full bg-muted">
                      <div
                        className={cn("h-full rounded-full", outcomeColor(k))}
                        style={{ width: `${(n / maxOutcome) * 100}%` }}
                      />
                    </div>
                  </li>
                ))}
              </ul>
            ) : (
              <Empty />
            )}
          </CardContent>
        </Card>
        <Card>
          <CardHeader>
            <CardTitle>
              {t("Événements de sécurité", "Security events")}
            </CardTitle>
          </CardHeader>
          <CardContent>
            {Object.keys(stats.security_events).length ? (
              <ul className="divide-y text-sm">
                {Object.entries(stats.security_events)
                  .sort((a, b) => b[1] - a[1])
                  .map(([k, n]) => (
                    <li
                      key={k}
                      className="flex items-center justify-between py-2 first:pt-0 last:pb-0"
                    >
                      <span>{SECURITY_EVENTS[k]?.[lang] ?? k}</span>
                      <span className="font-medium tabular-nums">{n}</span>
                    </li>
                  ))}
              </ul>
            ) : (
              <Empty />
            )}
          </CardContent>
        </Card>
      </div>

      {stats.blocked.length > 0 && (
        <Card>
          <CardHeader>
            <CardTitle>{t("Blocages en cours", "Active lockouts")}</CardTitle>
            <CardDescription>
              {t(
                "Après trop d'échecs, seul le code PIN reste possible jusqu'à la fin du délai.",
                "After too many failures, only the PIN code works until the lockout ends."
              )}
            </CardDescription>
          </CardHeader>
          <CardContent>
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>{t("Type", "Type")}</TableHead>
                  <TableHead>{t("Site", "Site")}</TableHead>
                  <TableHead>{t("Identifiant", "Identifier")}</TableHead>
                  <TableHead className="text-right">
                    {t("Fin dans", "Ends in")}
                  </TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {stats.blocked.map((b) => (
                  <TableRow key={`${b.kind}-${b.site}-${b.id}`}>
                    <TableCell>
                      {b.kind === "device"
                        ? t("Appareil", "Device")
                        : t("Personne", "Person")}
                    </TableCell>
                    <TableCell>{b.site}</TableCell>
                    <TableCell className="font-mono text-xs">{b.id}</TableCell>
                    <TableCell className="text-right tabular-nums">
                      {minutes(b.retry_after_s)}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </CardContent>
        </Card>
      )}

      <Card>
        <CardHeader>
          <CardTitle className="flex items-center gap-2">
            {t("Appareils", "Devices")}
            <Badge variant="secondary" className="tabular-nums">
              {devices}
            </Badge>
          </CardTitle>
          <CardDescription>
            {t(
              "Score passif sur les 50 dernières sessions acceptées : un appareil dont le 10e centile baisse mérite un coup d'œil.",
              "Passive score over the last 50 accepted sessions: a device whose 10th percentile drops deserves a look."
            )}
          </CardDescription>
        </CardHeader>
        <CardContent>
          {devices ? (
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>{t("Site", "Site")}</TableHead>
                  <TableHead>{t("Appareil", "Device")}</TableHead>
                  <TableHead className="text-right">
                    {t("Sessions", "Sessions")}
                  </TableHead>
                  <TableHead className="text-right">
                    {t("Acceptées", "Accepted")}
                  </TableHead>
                  <TableHead className="text-right">
                    {t("Suspectes", "Suspicious")}
                  </TableHead>
                  <TableHead className="text-right">
                    {t("Médiane", "Median")}
                  </TableHead>
                  <TableHead className="text-right">
                    {t("10e centile", "10th percentile")}
                  </TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {stats.devices.map((d) => (
                  <TableRow key={`${d.site}-${d.device}`}>
                    <TableCell>{d.site}</TableCell>
                    <TableCell className="font-mono text-xs">
                      {d.device}
                    </TableCell>
                    <TableCell className="text-right tabular-nums">
                      {d.sessions}
                    </TableCell>
                    <TableCell className="text-right tabular-nums">
                      {d.accepted}
                    </TableCell>
                    <TableCell className="text-right tabular-nums">
                      {d.spoof_suspected}
                    </TableCell>
                    <TableCell className="text-right tabular-nums">
                      {fmt(d.passive_median, 3)}
                    </TableCell>
                    <TableCell className="text-right tabular-nums">
                      {fmt(d.passive_p10, 3)}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          ) : (
            <Empty
              text={t(
                "Aucune identification pour l'instant.",
                "No identifications yet."
              )}
            />
          )}
        </CardContent>
      </Card>
    </div>
  )
}

/** Colour of a result: green accepted, red attack or block, amber other rejection. */
function outcomeColor(outcome: string) {
  if (outcome === "accepted") return "bg-emerald-500"
  if (outcome === "spoof_suspected" || outcome === "too_many_attempts")
    return "bg-red-500"
  if (outcome === "interrupted") return "bg-muted-foreground/50"
  return "bg-amber-500"
}

function Kpi({
  label,
  value,
  hint,
  tone,
}: {
  label: string
  value: React.ReactNode
  hint?: string
  tone?: "bad"
}) {
  return (
    <Card size="sm">
      <CardContent>
        <div className="text-sm text-muted-foreground">{label}</div>
        <div
          className={cn(
            "mt-1 text-4xl font-semibold tracking-tight tabular-nums",
            tone === "bad" && "text-red-500"
          )}
        >
          {value}
        </div>
        {hint && (
          <div className="mt-1 text-sm text-muted-foreground">{hint}</div>
        )}
      </CardContent>
    </Card>
  )
}

function Empty({ text }: { text?: string }) {
  const t = useT()
  return (
    <p className="text-sm text-muted-foreground">
      {text ?? t("Rien pour l'instant.", "Nothing yet.")}
    </p>
  )
}

/** A group of sessions: frontal (always), and during the movement (if any). */
function ScorePanel({
  title,
  description,
  buckets,
  front,
  turn,
  threshold,
}: {
  title: string
  description: string
  buckets: number[]
  front?: HistogramData
  turn?: HistogramData
  threshold: number
}) {
  const t = useT()
  return (
    <section className="rounded-xl border bg-muted/20 p-4">
      <h3 className="font-medium">{title}</h3>
      <p className="mt-1 text-sm text-muted-foreground">{description}</p>
      <div className="mt-4">
        <ScoreHistogram
          title={t("De face", "Frontal")}
          buckets={buckets}
          h={front}
          threshold={threshold}
        />
      </div>
      <div className="mt-4 border-t pt-4">
        {turn?.count ? (
          <ScoreHistogram
            title={t("Pendant le mouvement", "During the movement")}
            buckets={buckets}
            h={turn}
            threshold={threshold}
          />
        ) : (
          <div className="flex items-baseline justify-between text-sm">
            <span className="font-medium">
              {t("Pendant le mouvement", "During the movement")}
            </span>
            <span className="text-muted-foreground">
              {t("Aucune session pour l'instant", "No sessions yet")}
            </span>
          </div>
        )}
      </div>
    </section>
  )
}

/** Histogram of a series: Prometheus counts are cumulative, so we de-cumulate them. */
function ScoreHistogram({
  title,
  buckets,
  h,
  threshold,
}: {
  title: string
  buckets: number[]
  h?: HistogramData
  threshold: number
}) {
  const t = useT()
  const { lang } = useLang()
  const counts = h?.counts ?? []
  const bins = buckets.map((upper, i) => ({
    lower: i === 0 ? 0 : buckets[i - 1],
    upper,
    n: (counts[i] ?? 0) - (i === 0 ? 0 : (counts[i - 1] ?? 0)),
  }))
  const max = Math.max(1, ...bins.map((b) => b.n))
  const total = h?.count ?? 0
  // The threshold falls on the left edge of the first bucket above it.
  const cut = bins.findIndex((b) => b.upper > threshold)
  const thresholdLeft = `${((cut < 0 ? bins.length : cut) / bins.length) * 100}%`
  return (
    <figure>
      <figcaption className="mb-2 flex items-baseline justify-between text-sm">
        <span className="font-medium">{title}</span>
        <span className="text-muted-foreground">
          {t(
            `${total} session${total > 1 ? "s" : ""}`,
            `${total} session${total === 1 ? "" : "s"}`
          )}
          {total
            ? t(
                ` · moyenne ${fmt(h!.sum / total, 3)}`,
                ` · average ${fmt(h!.sum / total, 3)}`
              )
            : ""}
        </span>
      </figcaption>
      <div className="relative flex h-32 items-end gap-1 border-b border-border pt-5">
        <div
          className="pointer-events-none absolute inset-y-0 border-l-2 border-dashed border-amber-400/80"
          style={{ left: thresholdLeft }}
          aria-hidden
        />
        {total === 0 && (
          <span className="absolute inset-0 grid place-items-center">
            <span className="bg-card px-2 text-sm text-muted-foreground">
              {t("Aucune session pour l'instant", "No sessions yet")}
            </span>
          </span>
        )}
        {bins.map((b) => {
          const below = b.upper <= threshold
          return (
            <Tooltip key={b.upper}>
              <TooltipTrigger
                render={
                  <div className="group relative flex h-full flex-1 flex-col items-center justify-end" />
                }
                aria-label={t(
                  `${fmt(b.lower)} à ${fmt(b.upper)} : ${b.n}`,
                  `${fmt(b.lower)} to ${fmt(b.upper)}: ${b.n}`
                )}
              >
                {b.n > 0 && (
                  <span className="mb-1 text-xs font-medium tabular-nums">
                    {b.n}
                  </span>
                )}
                <div
                  className={cn(
                    "w-full max-w-12 rounded-t-[4px] transition-opacity group-hover:opacity-80",
                    below ? "bg-blue-500/35" : "bg-blue-500"
                  )}
                  style={{
                    height: b.n ? `${Math.max(4, (b.n / max) * 80)}%` : 0,
                  }}
                />
              </TooltipTrigger>
              <TooltipContent>
                {t(
                  `Score ${fmt(b.lower)}–${fmt(b.upper)} : ${b.n} session${b.n > 1 ? "s" : ""}`,
                  `Score ${fmt(b.lower)}–${fmt(b.upper)}: ${b.n} session${b.n === 1 ? "" : "s"}`
                )}
              </TooltipContent>
            </Tooltip>
          )
        })}
      </div>
      <div className="mt-1.5 flex gap-1 font-mono text-[11px] text-muted-foreground tabular-nums">
        {bins.map((b) => (
          <span key={b.upper} className="flex-1 text-center">
            {b.upper < 1
              ? b.upper
                  .toFixed(2)
                  .slice(1)
                  .replace(".", lang === "fr" ? "," : ".")
              : "1"}
          </span>
        ))}
      </div>
    </figure>
  )
}
