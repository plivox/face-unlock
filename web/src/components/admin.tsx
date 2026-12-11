import { useCallback, useEffect, useState } from "react"
import {
  BuildingIcon,
  CameraIcon,
  CpuIcon,
  DownloadIcon,
  LockIcon,
  PlusIcon,
  RefreshCwIcon,
  SlidersHorizontalIcon,
  UsersIcon,
} from "lucide-react"

import {
  api,
  HttpError,
  type CatalogModel,
  type ModelFile,
  type ModelsInfo,
  type SiteInfo,
} from "@/lib/api"
import { numberLocale, useLang, useT, type Lang, type T } from "@/lib/i18n"
import { fmt } from "@/lib/labels"
import { cn } from "@/lib/utils"
import { AdminTokenCard } from "@/components/admin-token"
import { SettingsCard } from "@/components/settings-card"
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
import { Input } from "@/components/ui/input"
import { Progress } from "@/components/ui/progress"
import { Skeleton } from "@/components/ui/skeleton"
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table"

/** Same rule as the service for `person_id`. */
const VALID_ID = /^[A-Za-z0-9._-]{1,64}$/

const mb = (bytes: number | null, lang: Lang) =>
  bytes == null
    ? "—"
    : `${(bytes / 1_000_000).toLocaleString(numberLocale(), { maximumFractionDigits: bytes < 10_000_000 ? 1 : 0 })} ${lang === "fr" ? "Mo" : "MB"}`

interface AdminProps {
  active: boolean
  site: string
  onSiteChange: (site: string) => void
  /** The site's people map (prepared by the application). */
  peopleCard: React.ReactNode
  /** Changes when the list of people changes: the site counts follow. */
  peopleVersion: unknown
  onEnroll: (name: string, personId: string | undefined) => void
  /** The token has just been entered: reload whatever depends on it. */
  onTokenSaved: () => void
  /** The decision settings changed: reload the service's status. */
  onSettingsChanged: () => void
  disabled: boolean
}

export function Admin({
  active,
  site,
  onSiteChange,
  peopleCard,
  peopleVersion,
  onEnroll,
  onTokenSaved,
  onSettingsChanged,
  disabled,
}: AdminProps) {
  const t = useT()
  const [sites, setSites] = useState<SiteInfo[] | null>(null)
  const [models, setModels] = useState<ModelsInfo | null>(null)
  const [error, setError] = useState<"token" | "closed" | string | null>(null)
  const [token, setToken] = useState(0)
  const [section, setSection] = useState<Section>(savedSection)
  const show = (next: Section) => {
    setSection(next)
    sessionStorage.setItem(SECTION_KEY, next)
  }

  const load = useCallback(
    () =>
      Promise.all([api.sites(), api.models()])
        .then(([s, m]) => {
          setSites(s.sites)
          setModels(m)
          setError(null)
        })
        .catch((e) => {
          if (e instanceof HttpError && e.status === 401) setError("token")
          else if (e instanceof HttpError && e.status === 404)
            setError("closed")
          else setError(e instanceof Error ? e.message : String(e))
        }),
    []
  )

  // Reload when the tab opens, when the people change or
  // when the token has just been entered.
  useEffect(() => {
    if (active) load()
  }, [active, load, peopleVersion, token])

  if (error === "token") {
    return (
      <AdminTokenCard
        onSaved={() => {
          setToken((n) => n + 1)
          onTokenSaved()
        }}
      />
    )
  }
  if (error === "closed") {
    return (
      <Alert className="mx-auto max-w-lg">
        <LockIcon />
        <AlertTitle>
          {t("Administration fermée", "Administration closed")}
        </AlertTitle>
        <AlertDescription>
          {t(
            "Hors démo, définissez FACE_UNLOCK_ADMIN_TOKEN pour ouvrir /v1/admin.",
            "Outside the demo, set FACE_UNLOCK_ADMIN_TOKEN to open /v1/admin."
          )}
        </AlertDescription>
      </Alert>
    )
  }

  return (
    <div className="space-y-4">
      {error && (
        <Alert variant="destructive">
          <AlertTitle>
            {t("Chargement impossible", "Could not load")}
          </AlertTitle>
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <h2 className="text-2xl font-semibold tracking-tight">
          {t("Administration", "Administration")}
        </h2>
        <p className="text-sm text-muted-foreground">
          {t(
            "Sites, personnes enrôlées et modèles du service.",
            "Sites, enrolled people and the service's models."
          )}
        </p>
        <span className="flex-1" />
        <Button variant="outline" onClick={() => load()}>
          <RefreshCwIcon /> {t("Actualiser", "Refresh")}
        </Button>
      </div>

      <div className="grid items-start gap-4 md:grid-cols-[230px_minmax(0,1fr)]">
        <AdminNav
          section={section}
          onSection={show}
          site={site}
          sites={sites}
          models={models}
        />
        <div className="min-w-0 space-y-4">
          {section === "sites" && (
            <SitesCard
              sites={sites}
              selected={site}
              onSelect={(next) => {
                onSiteChange(next)
                // Choosing a site leads to its people.
                show("people")
              }}
              disabled={disabled}
            />
          )}
          {section === "people" && (
            <>
              <EnrollCard site={site} onEnroll={onEnroll} disabled={disabled} />
              {peopleCard}
            </>
          )}
          {section === "models" && (
            <ModelsCard models={models} onChanged={load} />
          )}
          {section === "settings" && (
            <SettingsCard
              passiveAvailable={models?.passive_liveness.available ?? false}
              onChanged={() => {
                load()
                onSettingsChanged()
              }}
            />
          )}
        </div>
      </div>
    </div>
  )
}

// --- Side menu ----------------------------------------------------------------

type Section = "sites" | "people" | "models" | "settings"
const SECTION_KEY = "face-unlock-admin-section"

/** The section open last in this tab, people by default. */
function savedSection(): Section {
  const s = sessionStorage.getItem(SECTION_KEY)
  return s === "sites" || s === "models" || s === "settings" ? s : "people"
}

/** Side menu of the admin tab: a column on wide screens, a row on phones. */
function AdminNav({
  section,
  onSection,
  site,
  sites,
  models,
}: {
  section: Section
  onSection: (s: Section) => void
  site: string
  sites: SiteInfo[] | null
  models: ModelsInfo | null
}) {
  const t = useT()
  const people = sites?.find((s) => s.site === site)?.people ?? 0
  const present = models?.catalog.filter((m) => m.present).length
  const items: {
    id: Section
    icon: React.ComponentType<{ className?: string }>
    label: string
    hint: string
    count?: string
  }[] = [
    {
      id: "sites",
      icon: BuildingIcon,
      label: t("Sites", "Sites"),
      hint: t("Choisir ou ouvrir un site", "Choose or open a site"),
      count: sites ? String(sites.length) : undefined,
    },
    {
      id: "people",
      icon: UsersIcon,
      label: t("Personnes", "People"),
      hint: t(`Sur « ${site} »`, `On “${site}”`),
      count: sites ? String(people) : undefined,
    },
    {
      id: "settings",
      icon: SlidersHorizontalIcon,
      label: t("Réglages", "Settings"),
      hint: t("Seuils, vivacité, défi", "Thresholds, liveness, challenge"),
    },
    {
      id: "models",
      icon: CpuIcon,
      label: t("Modèles", "Models"),
      hint: t("Actif, fichiers, téléchargement", "Active, files, download"),
      count:
        models && present != null
          ? `${present}/${models.catalog.length}`
          : undefined,
    },
  ]
  return (
    <nav
      aria-label={t("Administration", "Administration")}
      className="md:sticky md:top-20"
    >
      <Card size="sm" className="max-md:py-1.5">
        <CardContent className="max-md:px-1.5">
          <ul className="flex gap-1 max-md:overflow-x-auto md:flex-col">
            {items.map(({ id, icon: Icon, label, hint, count }) => (
              <li key={id} className="max-md:flex-1">
                <button
                  type="button"
                  onClick={() => onSection(id)}
                  aria-current={section === id ? "page" : undefined}
                  className={cn(
                    "flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 text-left text-sm transition-colors outline-none hover:bg-muted focus-visible:ring-3 focus-visible:ring-ring/50 max-md:justify-center",
                    section === id && "bg-muted font-medium"
                  )}
                >
                  <Icon
                    className={cn(
                      "size-4 shrink-0 text-muted-foreground",
                      section === id && "text-foreground"
                    )}
                  />
                  <span className="min-w-0 md:flex-1">
                    <span className="block truncate">{label}</span>
                    <span className="block truncate text-xs font-normal text-muted-foreground max-md:hidden">
                      {hint}
                    </span>
                  </span>
                  {count != null && (
                    <Badge
                      variant="secondary"
                      className="tabular-nums max-sm:hidden"
                    >
                      {count}
                    </Badge>
                  )}
                </button>
              </li>
            ))}
          </ul>
        </CardContent>
      </Card>
    </nav>
  )
}

// --- Sites --------------------------------------------------------------------

function SitesCard({
  sites,
  selected,
  onSelect,
  disabled,
}: {
  sites: SiteInfo[] | null
  selected: string
  onSelect: (site: string) => void
  disabled: boolean
}) {
  const t = useT()
  const [draft, setDraft] = useState("")
  // The selected site, even if still empty (it will exist at its first enrolment).
  const rows: SiteInfo[] =
    sites == null
      ? []
      : sites.some((s) => s.site === selected)
        ? sites
        : [
            ...sites,
            {
              site: selected,
              people: 0,
              templates: 0,
              recent: 0,
              devices: 0,
              trusted_devices: 0,
            },
          ]
  return (
    <Card size="sm">
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          Sites
          {sites && (
            <Badge variant="secondary" className="tabular-nums">
              {sites.length}
            </Badge>
          )}
        </CardTitle>
        <CardDescription>
          {t(
            "Chaque site a sa galerie : on n'est reconnu que sur son site.",
            "Each site has its own gallery: people are only recognised on their own site."
          )}
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        {sites == null ? (
          <div className="space-y-2">
            <Skeleton className="h-14" />
            <Skeleton className="h-14" />
          </div>
        ) : (
          <ul className="grid gap-2 sm:grid-cols-2">
            {rows.map((s) => (
              <li key={s.site}>
                <button
                  type="button"
                  disabled={disabled}
                  onClick={() => onSelect(s.site)}
                  className={cn(
                    "flex w-full items-center gap-3 rounded-lg border px-3 py-2.5 text-left transition-colors hover:bg-muted/50 disabled:cursor-not-allowed disabled:opacity-60",
                    s.site === selected &&
                      "border-primary bg-primary/5 ring-3 ring-primary/15"
                  )}
                  aria-current={s.site === selected ? "true" : undefined}
                >
                  <span className="grid size-8 shrink-0 place-items-center rounded-lg bg-muted text-muted-foreground">
                    <BuildingIcon className="size-4" />
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="block truncate font-medium">{s.site}</span>
                    <span className="block text-xs text-muted-foreground">
                      {s.people
                        ? t(
                            `${s.people} personne${s.people > 1 ? "s" : ""} · ${s.devices} appareil${s.devices > 1 ? "s" : ""}`,
                            `${s.people} ${s.people === 1 ? "person" : "people"} · ${s.devices} device${s.devices === 1 ? "" : "s"}`
                          )
                        : t(
                            "vide : enrôlez une première personne",
                            "empty: enrol a first person"
                          )}
                    </span>
                  </span>
                  {s.trusted_devices > 0 && (
                    <Badge
                      variant="outline"
                      className="text-emerald-600 dark:text-emerald-400"
                      title={t("Appareils de confiance", "Trusted devices")}
                    >
                      {t(
                        `${s.trusted_devices} de confiance`,
                        `${s.trusted_devices} trusted`
                      )}
                    </Badge>
                  )}
                </button>
              </li>
            ))}
          </ul>
        )}
        <form
          className="flex gap-2"
          onSubmit={(e) => {
            e.preventDefault()
            if (draft.trim()) {
              onSelect(draft.trim())
              setDraft("")
            }
          }}
        >
          <Input
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            placeholder={t("Nouveau site", "New site")}
            aria-label={t("Nouveau site", "New site")}
            autoComplete="off"
            disabled={disabled}
          />
          <Button
            type="submit"
            variant="outline"
            disabled={disabled || !draft.trim()}
          >
            <PlusIcon /> {t("Ouvrir", "Open")}
          </Button>
        </form>
      </CardContent>
    </Card>
  )
}

// --- Enrolment ----------------------------------------------------------------

function EnrollCard({
  site,
  onEnroll,
  disabled,
}: {
  site: string
  onEnroll: (name: string, personId: string | undefined) => void
  disabled: boolean
}) {
  const t = useT()
  const [name, setName] = useState("")
  const [personId, setPersonId] = useState("")
  const idOk = !personId || VALID_ID.test(personId)
  return (
    <Card size="sm">
      <CardHeader>
        <CardTitle>
          {t(
            `Enrôler une personne sur « ${site} »`,
            `Enrol a person on “${site}”`
          )}
        </CardTitle>
        <CardDescription>
          {t(
            "À la caméra : la personne regarde l'écran, puis tourne lentement la tête dans toutes les directions jusqu'à remplir le cercle.",
            "At the camera: the person looks at the screen, then slowly turns their head in every direction until the circle is filled."
          )}
        </CardDescription>
      </CardHeader>
      <CardContent>
        <form
          className="flex flex-wrap items-end gap-3"
          onSubmit={(e) => {
            e.preventDefault()
            if (name.trim() && idOk)
              onEnroll(name.trim(), personId || undefined)
          }}
        >
          <label className="grid min-w-40 flex-1 gap-1.5 text-sm">
            <span className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">
              {t("Prénom", "First name")}
            </span>
            <Input
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={t("Prénom", "First name")}
              autoComplete="off"
              disabled={disabled}
            />
          </label>
          <label className="grid min-w-40 flex-1 gap-1.5 text-sm">
            <span className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">
              {t("Identifiant", "Identifier")}{" "}
              <span className="normal-case">
                {t("(facultatif)", "(optional)")}
              </span>
            </span>
            <Input
              value={personId}
              onChange={(e) => setPersonId(e.target.value)}
              placeholder={t(
                "matricule, ex. E-1042",
                "staff number, e.g. E-1042"
              )}
              autoComplete="off"
              aria-invalid={!idOk}
              disabled={disabled}
            />
          </label>
          <Button type="submit" disabled={disabled || !name.trim() || !idOk}>
            <CameraIcon /> {t("Enrôler à la caméra", "Enrol with the camera")}
          </Button>
        </form>
        <p
          className={cn(
            "mt-2 text-xs text-muted-foreground",
            !idOk && "text-destructive"
          )}
        >
          {idOk
            ? t(
                "L'identifiant est celui de la personne dans votre application : l'assertion le porte dans sub. Sans lui, le service attribue p001, p002…",
                "The identifier is the person's ID in your application: the assertion carries it in sub. Without it, the service assigns p001, p002…"
              )
            : t(
                "1 à 64 caractères parmi A-Z a-z 0-9 . _ -",
                "1 to 64 characters from A-Z a-z 0-9 . _ -"
              )}
        </p>
      </CardContent>
    </Card>
  )
}

// --- Models -------------------------------------------------------------------

const ROLES: Record<CatalogModel["role"], T> = {
  detector: { fr: "Détection", en: "Detection" },
  recognizer: { fr: "Reconnaissance", en: "Recognition" },
  liveness: { fr: "Vivacité passive", en: "Passive liveness" },
}

/** The catalogue files: present, to download, in progress. */
function ModelFiles({
  models,
  onChanged,
}: {
  models: ModelsInfo
  onChanged: () => void
}) {
  const t = useT()
  const { lang } = useLang()
  const [failed, setFailed] = useState<Record<string, string>>({})
  const running = models.catalog.some((m) => m.download?.state === "running")

  // During a download, the status is re-read twice per second.
  useEffect(() => {
    if (!running) return
    const timer = setInterval(onChanged, 500)
    return () => clearInterval(timer)
  }, [running, onChanged])

  const download = (file: string) => {
    setFailed((f) => {
      const rest = { ...f }
      delete rest[file]
      return rest
    })
    api
      .downloadModel(file)
      .catch((e) =>
        setFailed((f) => ({
          ...f,
          [file]:
            e instanceof HttpError && e.status === 409
              ? t("déjà présent ou en cours", "already present or in progress")
              : e instanceof Error
                ? e.message
                : String(e),
        }))
      )
      .finally(onChanged)
  }

  const loaded = (m: CatalogModel) =>
    m.role === "recognizer"
      ? m.file === models.active.file
      : m.role === "detector"
        ? m.file === models.detector.file && m.present
        : models.passive_liveness.available && m.present
  const threshold = (m: CatalogModel) =>
    models.recognizers.find((r) => r.file === m.file)?.default_threshold
  const pkg = models.catalog[0]?.package.replace(/\/[^/]*$/, "")

  return (
    <div className="space-y-2">
      <Table>
        <TableHeader>
          <TableRow>
            <TableHead>{t("Fichier", "File")}</TableHead>
            <TableHead>{t("Rôle", "Role")}</TableHead>
            <TableHead>{t("Licence", "Licence")}</TableHead>
            <TableHead>{t("Version", "Version")}</TableHead>
            <TableHead className="text-right">{t("Taille", "Size")}</TableHead>
            <TableHead className="text-right">{t("État", "Status")}</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {models.catalog.map((m) => {
            const d = m.download
            const th = threshold(m)
            return (
              <TableRow key={m.file}>
                <TableCell className="max-w-72 whitespace-normal">
                  <div className="font-mono text-xs">{m.file}</div>
                  <div className="text-xs text-muted-foreground">
                    {m.description}
                  </div>
                </TableCell>
                <TableCell className="text-muted-foreground">
                  {ROLES[m.role][lang]}
                  {th != null && (
                    <div className="text-xs">
                      {t("seuil", "threshold")} {fmt(th)}
                    </div>
                  )}
                </TableCell>
                <TableCell className="font-mono text-xs text-muted-foreground">
                  {m.license}
                </TableCell>
                <TableCell title={m.digest ?? undefined}>
                  {m.version ? (
                    <span className="font-mono text-xs">{m.version}</span>
                  ) : (
                    <span className="text-xs text-muted-foreground">
                      {t("non publiée", "not published")}
                    </span>
                  )}
                </TableCell>
                <TableCell className="text-right tabular-nums">
                  {m.present
                    ? mb(m.size_bytes, lang)
                    : d?.total_bytes
                      ? mb(d.total_bytes, lang)
                      : "—"}
                </TableCell>
                <TableCell className="text-right">
                  {d?.state === "running" ? (
                    <div className="ml-auto w-28 space-y-1 text-left">
                      <div className="text-xs text-muted-foreground tabular-nums">
                        {d.total_bytes
                          ? t(
                              `${Math.floor((100 * d.received_bytes) / d.total_bytes)} %`,
                              `${Math.floor((100 * d.received_bytes) / d.total_bytes)}%`
                            )
                          : t("connexion…", "connecting…")}
                      </div>
                      <Progress
                        value={
                          d.total_bytes
                            ? (100 * d.received_bytes) / d.total_bytes
                            : null
                        }
                      />
                    </div>
                  ) : loaded(m) ? (
                    <Badge>
                      {m.role === "recognizer"
                        ? t("actif", "active")
                        : t("chargé", "loaded")}
                    </Badge>
                  ) : m.present ? (
                    <Badge
                      variant="outline"
                      title={
                        d?.state === "done"
                          ? t(
                              "Téléchargé : sert au prochain démarrage",
                              "Downloaded: used from the next start"
                            )
                          : undefined
                      }
                    >
                      {d?.state === "done"
                        ? t("téléchargé", "downloaded")
                        : t("présent", "present")}
                    </Badge>
                  ) : m.version ? (
                    <div className="flex flex-col items-end gap-1">
                      <Button
                        size="sm"
                        variant="outline"
                        disabled={running}
                        onClick={() => download(m.file)}
                      >
                        <DownloadIcon />
                        {d?.state === "failed"
                          ? t("Réessayer", "Retry")
                          : t("Télécharger", "Download")}
                      </Button>
                      {(d?.state === "failed" || failed[m.file]) && (
                        <span
                          className="max-w-48 text-xs text-destructive"
                          title={d?.error ?? failed[m.file]}
                        >
                          {t("Échec :", "Failed:")} {failed[m.file] ?? d?.error}
                        </span>
                      )}
                    </div>
                  ) : (
                    <Badge variant="outline" className="text-muted-foreground">
                      {t("absent", "missing")}
                    </Badge>
                  )}
                </TableCell>
              </TableRow>
            )
          })}
        </TableBody>
      </Table>
      <p className="text-xs text-muted-foreground">
        {t("Publiés en paquets OCI sur", "Published as OCI packages on")}{" "}
        <code className="font-mono">{pkg}</code>
        {t(
          ", chaque version épinglée par son empreinte dans",
          ", each version pinned by its digest in"
        )}{" "}
        <code className="font-mono">models/catalog.json</code>
        {t(
          ". Le service vérifie le fichier avant de l'écrire ; un modèle téléchargé sert au prochain démarrage.",
          ". The service checks the file before writing it; a downloaded model is used from the next start."
        )}
      </p>
    </div>
  )
}

function FileState({ f }: { f: ModelFile }) {
  const t = useT()
  const { lang } = useLang()
  return f.present ? (
    <span className="text-muted-foreground">{mb(f.size_bytes, lang)}</span>
  ) : (
    <span className="text-destructive">{t("absent", "missing")}</span>
  )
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
      <dl className="space-y-2 text-sm">{children}</dl>
    </section>
  )
}

function Row({ k, children }: { k: string; children: React.ReactNode }) {
  return (
    <div className="flex items-baseline justify-between gap-3">
      <dt className="text-muted-foreground">{k}</dt>
      <dd className="min-w-0 text-right font-medium break-words tabular-nums">
        {children}
      </dd>
    </div>
  )
}

function ModelsCard({
  models,
  onChanged,
}: {
  models: ModelsInfo | null
  onChanged: () => void
}) {
  const t = useT()
  if (!models) return <Skeleton className="h-64 rounded-xl" />
  const a = models.active
  const pl = models.passive_liveness
  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <CpuIcon className="size-4" /> {t("Modèles", "Models")}
        </CardTitle>
        <CardDescription>
          {t(
            "Le modèle de reconnaissance se choisit au démarrage (FACE_UNLOCK_RECOGNIZER). En changer demande de réenrôler tout le monde : les empreintes d'un modèle ne se comparent pas à celles d'un autre.",
            "The recognition model is chosen at startup (FACE_UNLOCK_RECOGNIZER). Changing it means re-enrolling everyone: one model's templates cannot be compared with another's."
          )}
        </CardDescription>
        <CardAction className="flex flex-wrap gap-1.5">
          <Badge variant="outline" className="font-mono">
            {models.engine}
          </Badge>
          <Badge variant="outline" className="font-mono">
            {models.engine === "onnxruntime"
              ? `${models.workers} × ${models.threads_per_worker} threads`
              : t(
                  `${models.workers} travailleurs`,
                  `${models.workers} worker${models.workers === 1 ? "" : "s"}`
                )}
          </Badge>
        </CardAction>
      </CardHeader>
      <CardContent className="space-y-4">
        <div className="grid gap-3 md:grid-cols-3">
          <Tile title={t("Reconnaissance", "Recognition")}>
            <Row k={t("Modèle", "Model")}>{a.name}</Row>
            <Row k={t("Seuil", "Threshold")}>
              {fmt(a.threshold)}
              {a.threshold !== a.default_threshold && (
                <span className="font-normal text-muted-foreground">
                  {" "}
                  ({t("défaut", "default")} {fmt(a.default_threshold)})
                </span>
              )}
            </Row>
            <Row k={t("Marge sur le 2e", "Margin over 2nd")}>
              {fmt(a.margin)}
            </Row>
            <Row k={t("Licence", "Licence")}>
              <span className="font-normal">{a.license}</span>
            </Row>
            <Row k={t("Empreinte", "Fingerprint")}>
              <code className="font-mono text-xs break-all">{a.model_id}</code>
            </Row>
          </Tile>
          <Tile title={t("Détection", "Detection")}>
            <Row k={t("Modèle", "Model")}>YuNet</Row>
            <Row k={t("Fichier", "File")}>
              <code className="font-mono text-xs break-all">
                {models.detector.file}
              </code>
            </Row>
            <Row k={t("Taille", "Size")}>
              <FileState f={models.detector} />
            </Row>
          </Tile>
          <Tile title={t("Vivacité passive", "Passive liveness")}>
            <Row k={t("État", "Status")}>
              {pl.available ? (
                <span className="text-emerald-600 dark:text-emerald-400">
                  {t("chargée", "loaded")}
                </span>
              ) : (
                <span className="text-destructive">
                  {t("absente", "missing")}
                </span>
              )}
            </Row>
            <Row k={t("Seuil", "Threshold")}>
              {fmt(pl.threshold)} ·{" "}
              {t(
                `médiane de ${pl.frames} images`,
                `median of ${pl.frames} frames`
              )}
            </Row>
            {pl.models.map((m) => (
              <Row key={m.file} k={`MiniFASNet ×${fmt(m.crop_scale, 1)}`}>
                <FileState f={m} />
              </Row>
            ))}
          </Tile>
        </div>
        <ModelFiles models={models} onChanged={onChanged} />
      </CardContent>
    </Card>
  )
}
