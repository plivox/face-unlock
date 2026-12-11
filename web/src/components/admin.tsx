import { useCallback, useEffect, useState } from "react"
import {
  BuildingIcon,
  CameraIcon,
  CpuIcon,
  DownloadIcon,
  LockIcon,
  PlusIcon,
  RefreshCwIcon,
} from "lucide-react"

import {
  api,
  HttpError,
  type CatalogModel,
  type ModelFile,
  type ModelsInfo,
  type SiteInfo,
} from "@/lib/api"
import { fmt } from "@/lib/labels"
import { cn } from "@/lib/utils"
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

const mb = (bytes: number | null) =>
  bytes == null
    ? "—"
    : `${(bytes / 1_000_000).toLocaleString("fr-CH", { maximumFractionDigits: bytes < 10_000_000 ? 1 : 0 })} Mo`

const plural = (n: number, word: string) => `${n} ${word}${n > 1 ? "s" : ""}`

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
  disabled,
}: AdminProps) {
  const [sites, setSites] = useState<SiteInfo[] | null>(null)
  const [models, setModels] = useState<ModelsInfo | null>(null)
  const [error, setError] = useState<"token" | "closed" | string | null>(null)
  const [token, setToken] = useState(0)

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
          setToken((t) => t + 1)
          onTokenSaved()
        }}
      />
    )
  }
  if (error === "closed") {
    return (
      <Alert className="mx-auto max-w-lg">
        <LockIcon />
        <AlertTitle>Administration fermée</AlertTitle>
        <AlertDescription>
          Hors démo, définissez FACE_ADMIN_TOKEN pour ouvrir /v1/admin.
        </AlertDescription>
      </Alert>
    )
  }

  return (
    <div className="space-y-4">
      {error && (
        <Alert variant="destructive">
          <AlertTitle>Chargement impossible</AlertTitle>
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <h2 className="text-2xl font-semibold tracking-tight">
          Administration
        </h2>
        <p className="text-sm text-muted-foreground">
          Sites, personnes enrôlées et modèles du service.
        </p>
        <span className="flex-1" />
        <Button variant="outline" onClick={() => load()}>
          <RefreshCwIcon /> Actualiser
        </Button>
      </div>

      <div className="grid items-start gap-4 lg:grid-cols-[300px_minmax(0,1fr)]">
        <SitesCard
          sites={sites}
          selected={site}
          onSelect={onSiteChange}
          disabled={disabled}
        />
        <div className="grid min-w-0 gap-4">
          <EnrollCard site={site} onEnroll={onEnroll} disabled={disabled} />
          {peopleCard}
        </div>
      </div>

      <ModelsCard models={models} onChanged={load} />
    </div>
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
          Chaque site a sa galerie : on n'est reconnu que sur son site.
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        {sites == null ? (
          <div className="space-y-2">
            <Skeleton className="h-14" />
            <Skeleton className="h-14" />
          </div>
        ) : (
          <ul className="space-y-1.5">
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
                        ? `${plural(s.people, "personne")} · ${plural(s.devices, "appareil")}`
                        : "vide : enrôlez une première personne"}
                    </span>
                  </span>
                  {s.trusted_devices > 0 && (
                    <Badge
                      variant="outline"
                      className="text-emerald-600 dark:text-emerald-400"
                      title="Appareils de confiance"
                    >
                      {s.trusted_devices} de confiance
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
            placeholder="Nouveau site"
            aria-label="Nouveau site"
            autoComplete="off"
            disabled={disabled}
          />
          <Button
            type="submit"
            variant="outline"
            disabled={disabled || !draft.trim()}
          >
            <PlusIcon /> Ouvrir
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
  const [name, setName] = useState("")
  const [personId, setPersonId] = useState("")
  const idOk = !personId || VALID_ID.test(personId)
  return (
    <Card size="sm">
      <CardHeader>
        <CardTitle>Enrôler une personne sur « {site} »</CardTitle>
        <CardDescription>
          À la caméra : la personne regarde l'écran, puis tourne lentement la
          tête dans toutes les directions jusqu'à remplir le cercle.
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
              Prénom
            </span>
            <Input
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="Prénom"
              autoComplete="off"
              disabled={disabled}
            />
          </label>
          <label className="grid min-w-40 flex-1 gap-1.5 text-sm">
            <span className="text-xs font-semibold tracking-wider text-muted-foreground uppercase">
              Identifiant <span className="normal-case">(facultatif)</span>
            </span>
            <Input
              value={personId}
              onChange={(e) => setPersonId(e.target.value)}
              placeholder="matricule, ex. E-1042"
              autoComplete="off"
              aria-invalid={!idOk}
              disabled={disabled}
            />
          </label>
          <Button type="submit" disabled={disabled || !name.trim() || !idOk}>
            <CameraIcon /> Enrôler à la caméra
          </Button>
        </form>
        <p
          className={cn(
            "mt-2 text-xs text-muted-foreground",
            !idOk && "text-destructive"
          )}
        >
          {idOk
            ? "L'identifiant est celui de la personne dans votre application : l'assertion le porte dans sub. Sans lui, le service attribue p001, p002…"
            : "1 à 64 caractères parmi A-Z a-z 0-9 . _ -"}
        </p>
      </CardContent>
    </Card>
  )
}

// --- Models -------------------------------------------------------------------

const ROLES: Record<CatalogModel["role"], string> = {
  detector: "Détection",
  recognizer: "Reconnaissance",
  liveness: "Vivacité passive",
}

/** The catalogue files: present, to download, in progress. */
function ModelFiles({
  models,
  onChanged,
}: {
  models: ModelsInfo
  onChanged: () => void
}) {
  const [failed, setFailed] = useState<Record<string, string>>({})
  const running = models.catalog.some((m) => m.download?.state === "running")

  // During a download, the status is re-read twice per second.
  useEffect(() => {
    if (!running) return
    const t = setInterval(onChanged, 500)
    return () => clearInterval(t)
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
              ? "déjà présent ou en cours"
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
            <TableHead>Fichier</TableHead>
            <TableHead>Rôle</TableHead>
            <TableHead>Licence</TableHead>
            <TableHead>Version</TableHead>
            <TableHead className="text-right">Taille</TableHead>
            <TableHead className="text-right">État</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {models.catalog.map((m) => {
            const d = m.download
            const t = threshold(m)
            return (
              <TableRow key={m.file}>
                <TableCell className="max-w-72 whitespace-normal">
                  <div className="font-mono text-xs">{m.file}</div>
                  <div className="text-xs text-muted-foreground">
                    {m.description}
                  </div>
                </TableCell>
                <TableCell className="text-muted-foreground">
                  {ROLES[m.role]}
                  {t != null && <div className="text-xs">seuil {fmt(t)}</div>}
                </TableCell>
                <TableCell className="font-mono text-xs text-muted-foreground">
                  {m.license}
                </TableCell>
                <TableCell title={m.digest ?? undefined}>
                  {m.version ? (
                    <span className="font-mono text-xs">{m.version}</span>
                  ) : (
                    <span className="text-xs text-muted-foreground">
                      non publiée
                    </span>
                  )}
                </TableCell>
                <TableCell className="text-right tabular-nums">
                  {m.present
                    ? mb(m.size_bytes)
                    : d?.total_bytes
                      ? mb(d.total_bytes)
                      : "—"}
                </TableCell>
                <TableCell className="text-right">
                  {d?.state === "running" ? (
                    <div className="ml-auto w-28 space-y-1 text-left">
                      <div className="text-xs text-muted-foreground tabular-nums">
                        {d.total_bytes
                          ? `${Math.floor((100 * d.received_bytes) / d.total_bytes)} %`
                          : "connexion…"}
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
                      {m.role === "recognizer" ? "actif" : "chargé"}
                    </Badge>
                  ) : m.present ? (
                    <Badge
                      variant="outline"
                      title={
                        d?.state === "done"
                          ? "Téléchargé : sert au prochain démarrage"
                          : undefined
                      }
                    >
                      {d?.state === "done" ? "téléchargé" : "présent"}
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
                        {d?.state === "failed" ? "Réessayer" : "Télécharger"}
                      </Button>
                      {(d?.state === "failed" || failed[m.file]) && (
                        <span
                          className="max-w-48 text-xs text-destructive"
                          title={d?.error ?? failed[m.file]}
                        >
                          Échec : {failed[m.file] ?? d?.error}
                        </span>
                      )}
                    </div>
                  ) : (
                    <Badge variant="outline" className="text-muted-foreground">
                      absent
                    </Badge>
                  )}
                </TableCell>
              </TableRow>
            )
          })}
        </TableBody>
      </Table>
      <p className="text-xs text-muted-foreground">
        Publiés en paquets OCI sur <code className="font-mono">{pkg}</code>,
        chaque version épinglée par son empreinte dans{" "}
        <code className="font-mono">models/catalog.json</code>. Le service
        vérifie le fichier avant de l'écrire ; un modèle téléchargé sert au
        prochain démarrage.
      </p>
    </div>
  )
}

function FileState({ f }: { f: ModelFile }) {
  return f.present ? (
    <span className="text-muted-foreground">{mb(f.size_bytes)}</span>
  ) : (
    <span className="text-destructive">absent</span>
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
  if (!models) return <Skeleton className="h-64 rounded-xl" />
  const a = models.active
  const pl = models.passive_liveness
  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <CpuIcon className="size-4" /> Modèles
        </CardTitle>
        <CardDescription>
          Le modèle de reconnaissance se choisit au démarrage (FACE_RECOGNIZER).
          En changer demande de réenrôler tout le monde : les empreintes d'un
          modèle ne se comparent pas à celles d'un autre.
        </CardDescription>
        <CardAction className="flex flex-wrap gap-1.5">
          <Badge variant="outline" className="font-mono">
            {models.engine}
          </Badge>
          <Badge variant="outline" className="font-mono">
            {models.engine === "onnxruntime"
              ? `${models.workers} × ${models.threads_per_worker} threads`
              : `${models.workers} travailleurs`}
          </Badge>
        </CardAction>
      </CardHeader>
      <CardContent className="space-y-4">
        <div className="grid gap-3 md:grid-cols-3">
          <Tile title="Reconnaissance">
            <Row k="Modèle">{a.name}</Row>
            <Row k="Seuil">
              {fmt(a.threshold)}
              {a.threshold !== a.default_threshold && (
                <span className="font-normal text-muted-foreground">
                  {" "}
                  (défaut {fmt(a.default_threshold)})
                </span>
              )}
            </Row>
            <Row k="Marge sur le 2e">{fmt(a.margin)}</Row>
            <Row k="Licence">
              <span className="font-normal">{a.license}</span>
            </Row>
            <Row k="Empreinte">
              <code className="font-mono text-xs break-all">{a.model_id}</code>
            </Row>
          </Tile>
          <Tile title="Détection">
            <Row k="Modèle">YuNet</Row>
            <Row k="Fichier">
              <code className="font-mono text-xs break-all">
                {models.detector.file}
              </code>
            </Row>
            <Row k="Taille">
              <FileState f={models.detector} />
            </Row>
          </Tile>
          <Tile title="Vivacité passive">
            <Row k="État">
              {pl.available ? (
                <span className="text-emerald-600 dark:text-emerald-400">
                  chargée
                </span>
              ) : (
                <span className="text-destructive">absente</span>
              )}
            </Row>
            <Row k="Seuil">
              {fmt(pl.threshold)} · médiane de {pl.frames} images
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
