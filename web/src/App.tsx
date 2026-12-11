import { useCallback, useEffect, useState } from "react"
import {
  BuildingIcon,
  InfoIcon,
  MonitorIcon,
  MoonIcon,
  PlayIcon,
  RotateCcwIcon,
  ScanFaceIcon,
  Settings2Icon,
  SquareIcon,
  SunIcon,
} from "lucide-react"
import { toast } from "sonner"

import {
  api,
  HttpError,
  type Health,
  type LivenessMode,
  type Person,
  type SiteInfo,
  type SessionMode,
} from "@/lib/api"
import { forgetDeviceKey, getDeviceKey } from "@/lib/device-key"
import { useLang, useT, type Lang } from "@/lib/i18n"
import { fmt } from "@/lib/labels"
import { cn } from "@/lib/utils"
import { useCamera } from "@/hooks/use-camera"
import { useDeviceId } from "@/hooks/use-device-id"
import { useLiveSession, type Outcome } from "@/hooks/use-live-session"
import { LivenessPicker } from "@/components/liveness-picker"
import { Admin } from "@/components/admin"
import { savedAdminToken } from "@/components/admin-token"
import { Monitoring } from "@/components/monitoring"
import {
  PeopleCard,
  PoseChips,
  ResultCard,
  StepBar,
  TechCard,
} from "@/components/session-panels"
import { Stage } from "@/components/stage"
import { useTheme } from "@/components/theme-provider"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card, CardContent } from "@/components/ui/card"
import { Input } from "@/components/ui/input"
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectSeparator,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select"
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip"

/** Site picker entry that leads to site administration. */
const MANAGE_SITES = "\u0000gerer"

export function App() {
  const t = useT()
  const [tab, setTab] = useState("live")
  const [health, setHealth] = useState<Health | null>(null)
  const [healthError, setHealthError] = useState(false)
  const [mode, setMode] = useState<SessionMode>("identify")
  const [name, setName] = useState("")
  /** Enrolment: the person's identifier in the application (optional). */
  const [personId, setPersonId] = useState("")
  const [liveness, setLiveness] = useState<LivenessMode>("challenge")
  const [site, setSite] = useState("demo")
  // Sites known to the service (admin), for the site picker in the header.
  const [knownSites, setKnownSites] = useState<SiteInfo[]>([])
  const [people, setPeople] = useState<Person[] | null>(null)
  const [device, renewDevice] = useDeviceId()
  const camera = useCamera()
  const { view, start, stop, reset } = useLiveSession(camera.videoRef)
  const running = view.status === "connecting" || view.status === "running"

  useEffect(() => {
    api
      .health()
      .then((h) => {
        setHealth(h)
        setLiveness(h.liveness)
      })
      .catch(() => setHealthError(true))
  }, [])

  // Sites follow enrolments and deletions (list of people).
  useEffect(() => {
    api
      .sites()
      .then((r) => setKnownSites(r.sites))
      .catch(() => setKnownSites([]))
  }, [people])
  // The current site is included, even if empty (opened from administration).
  const siteOptions: { site: string; detail: string }[] = [
    ...new Set([...knownSites.map((s) => s.site), site]),
  ]
    .sort()
    .map((name) => {
      const info = knownSites.find((s) => s.site === name)
      return {
        site: name,
        detail: info?.people
          ? t(
              `${info.people} personne${info.people > 1 ? "s" : ""} · ${info.devices} appareil${info.devices > 1 ? "s" : ""}`,
              `${info.people} ${info.people > 1 ? "people" : "person"} · ${info.devices} device${info.devices > 1 ? "s" : ""}`
            )
          : t("vide", "empty"),
      }
    })

  // Kept as a kind, so the message follows the language without a new request.
  const [peopleError, setPeopleError] = useState<"auth" | "failed" | null>(null)
  const refreshPeople = useCallback(
    () =>
      api
        .gallery(site)
        .then((r) => {
          setPeople(r.people)
          setPeopleError(null)
        })
        .catch((e) => {
          setPeople([])
          setPeopleError(
            e instanceof HttpError && e.status === 401 ? "auth" : "failed"
          )
        }),
    [site]
  )

  /** Administration action: clear message if the token is missing. */
  const adminAction = async (run: () => Promise<void>) => {
    try {
      await run()
    } catch (e) {
      toast.error(
        e instanceof HttpError && e.status === 401
          ? t(
              "Jeton administrateur requis (onglet Surveillance)",
              "Admin token required (Monitoring tab)"
            )
          : t("Action impossible", "Action failed")
      )
    }
    refreshPeople()
  }

  useEffect(() => {
    refreshPeople()
  }, [refreshPeople])

  // After a successful enrolment: updated list, and ready to identify.
  const onOutcome = (o: Outcome) => {
    if (o.type === "result" && o.status === "enrolled") {
      refreshPeople()
      setMode("identify")
      setName("")
      setPersonId("")
    }
    // Confident identification: the profile may have gained a recent template.
    if (
      o.type === "result" &&
      o.status === "accepted" &&
      o.template_update?.status === "added"
    ) {
      refreshPeople()
    }
  }

  const go = async () => {
    if (running) return stop()
    if (mode === "enroll" && !name.trim()) {
      document.getElementById("enroll-name")?.focus()
      return
    }
    if (!(await camera.ensure())) return
    start({
      mode,
      site,
      device,
      // Enrolment does not need to prove the device.
      deviceKey: mode === "identify" ? await getDeviceKey() : null,
      name: name.trim() || undefined,
      personId: personId.trim() || undefined,
      adminToken: savedAdminToken() || undefined,
      liveness,
      onOutcome,
    })
  }

  const changeMode = (m: SessionMode) => {
    setMode(m)
    reset(m)
  }

  const idleText =
    mode === "enroll"
      ? t(
          "Indiquez votre prénom, puis « Commencer »",
          "Enter your first name, then “Start”"
        )
      : t(
          "Appuyez sur « Commencer » et regardez l'écran",
          "Press “Start” and look at the screen"
        )
  const stepsMode = view.outcome ? view.mode : mode
  const passiveOff = health?.passive_available === false

  const peopleCard = (
    <PeopleCard
      site={site}
      people={people}
      persistent={health?.gallery_persistent}
      disabled={running}
      error={
        peopleError === "auth"
          ? t(
              "Jeton administrateur requis : saisissez-le dans l'onglet Surveillance.",
              "Admin token required: enter it in the Monitoring tab."
            )
          : peopleError === "failed"
            ? t("Liste indisponible.", "List unavailable.")
            : null
      }
      onRevokeTrust={(p, keyId) =>
        adminAction(async () => {
          const { revoked } = await api.revokeTrust(site, p.person_id, keyId)
          if (revoked)
            toast.success(
              t(
                `Confiance retirée pour ${p.name}`,
                `Trust withdrawn for ${p.name}`
              )
            )
        })
      }
      onForgetRecent={(p) =>
        adminAction(async () => {
          const { removed } = await api.forgetRecent(site, p.person_id)
          toast.success(
            t(
              `${removed} empreinte${removed > 1 ? "s" : ""} récente${removed > 1 ? "s" : ""} de ${p.name} effacée${removed > 1 ? "s" : ""}`,
              `${removed} recent template${removed > 1 ? "s" : ""} of ${p.name} erased`
            )
          )
        })
      }
      onDelete={(p) =>
        adminAction(async () => {
          await api.deletePerson(site, p.person_id)
          toast.success(
            t(
              `${p.name} supprimé·e, avec ses appareils`,
              `${p.name} deleted, along with their devices`
            )
          )
        })
      }
      onClear={() =>
        adminAction(async () => {
          await api.clearGallery(site)
          toast.success(t(`Site « ${site} » vidé`, `Site “${site}” cleared`))
        })
      }
    />
  )

  return (
    <div className="min-h-svh bg-muted/40">
      <Tabs value={tab} onValueChange={(v) => setTab(String(v))}>
        <header className="sticky top-0 z-20 border-b bg-background/85 backdrop-blur">
          <div className="mx-auto flex max-w-6xl items-center gap-2 px-4 py-2.5 max-sm:flex-wrap sm:gap-3">
            <div className="flex items-center gap-2.5">
              <span className="grid size-9 place-items-center rounded-lg bg-primary text-primary-foreground">
                <ScanFaceIcon className="size-5" />
              </span>
              <h1 className="font-semibold tracking-tight whitespace-nowrap max-[400px]:sr-only">
                Face Unlock
              </h1>
            </div>
            {health ? (
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Badge
                      variant="outline"
                      className="font-mono max-xl:hidden"
                    />
                  }
                >
                  {health.model_id.split(":")[0]} · {t("seuil", "threshold")}{" "}
                  {fmt(health.suggested_threshold)}
                </TooltipTrigger>
                <TooltipContent>
                  {health.model_id} — {health.license}
                </TooltipContent>
              </Tooltip>
            ) : healthError ? (
              <Badge variant="destructive">
                {t("Service injoignable", "Service unreachable")}
              </Badge>
            ) : null}
            <span className="flex-1" />
            {/* On phones, the tabs take a second row of their own. */}
            <TabsList className="max-sm:order-last max-sm:w-full">
              <TabsTrigger value="live">{t("Démo", "Demo")}</TabsTrigger>
              <TabsTrigger value="monitoring">
                {t("Surveillance", "Monitoring")}
              </TabsTrigger>
              <TabsTrigger value="admin">
                {t("Administration", "Admin")}
              </TabsTrigger>
            </TabsList>
            <div className="flex items-center gap-2 max-md:hidden">
              <span
                id="site-label"
                className="ml-2 text-sm text-muted-foreground"
              >
                Site
              </span>
              <Select
                items={[
                  ...siteOptions.map((o) => ({ value: o.site, label: o.site })),
                  {
                    value: MANAGE_SITES,
                    label: t("Gérer les sites…", "Manage sites…"),
                  },
                ]}
                value={site}
                onValueChange={(v) => {
                  if (v === MANAGE_SITES) setTab("admin")
                  else if (v) setSite(String(v))
                }}
                disabled={running}
              >
                <SelectTrigger
                  className="h-9 w-44 font-medium"
                  aria-labelledby="site-label"
                >
                  <BuildingIcon className="text-muted-foreground" />
                  <SelectValue />
                </SelectTrigger>
                <SelectContent
                  align="end"
                  alignItemWithTrigger={false}
                  className="w-64 p-1"
                >
                  <SelectGroup className="p-0">
                    <SelectLabel className="px-2 pt-1.5 pb-1 font-medium">
                      Sites
                    </SelectLabel>
                    {siteOptions.map((o) => (
                      <SelectItem
                        key={o.site}
                        value={o.site}
                        className="gap-2.5 py-1.5 pl-2"
                      >
                        <span className="grid size-7 shrink-0 place-items-center rounded-md bg-muted text-muted-foreground">
                          <BuildingIcon className="size-3.5" />
                        </span>
                        <span className="flex min-w-0 flex-col">
                          <span className="truncate font-medium">{o.site}</span>
                          <span className="text-xs text-muted-foreground">
                            {o.detail}
                          </span>
                        </span>
                      </SelectItem>
                    ))}
                  </SelectGroup>
                  <SelectSeparator className="mx-0 my-1" />
                  <SelectItem
                    value={MANAGE_SITES}
                    className="gap-2.5 py-2 pl-2 text-muted-foreground"
                  >
                    <Settings2Icon className="size-4" />
                    {t("Gérer les sites…", "Manage sites…")}
                  </SelectItem>
                </SelectContent>
              </Select>
            </div>
            <LangSwitch />
            <ThemeButton />
          </div>
        </header>

        <TabsContent value="live">
          <main className="mx-auto grid max-w-6xl gap-4 px-4 py-4 lg:grid-cols-[minmax(0,1fr)_360px]">
            <Card className="gap-0 py-0">
              <CardContent className="space-y-3 p-3 sm:space-y-4 sm:p-4">
                <StepBar mode={stepsMode} liveness={liveness} view={view} />
                <Stage
                  videoRef={camera.videoRef}
                  cameraActive={camera.active}
                  cameraMuted={camera.muted}
                  cameraError={camera.error}
                  view={view}
                  passiveThreshold={health?.passive_threshold ?? 0.9}
                  idleText={idleText}
                />
                {view.poses && <PoseChips poses={view.poses} />}
              </CardContent>
              <div className="flex flex-wrap items-end gap-x-4 gap-y-3 border-t p-3 sm:p-4">
                <Field label={t("Action", "Action")}>
                  <ToggleGroup
                    variant="outline"
                    spacing={0}
                    value={[mode]}
                    onValueChange={(v) =>
                      v[0] && changeMode(v[0] as SessionMode)
                    }
                    disabled={running}
                    aria-label={t("Action", "Action")}
                  >
                    <ToggleGroupItem value="identify">
                      {t("S'identifier", "Identify")}
                    </ToggleGroupItem>
                    <ToggleGroupItem value="enroll">
                      {t("S'enrôler", "Enrol")}
                    </ToggleGroupItem>
                  </ToggleGroup>
                </Field>
                {mode === "enroll" ? (
                  <>
                    <Field
                      label={t("Prénom", "First name")}
                      htmlFor="enroll-name"
                    >
                      <Input
                        id="enroll-name"
                        autoFocus
                        className="w-44"
                        placeholder={t("Prénom", "First name")}
                        autoComplete="off"
                        value={name}
                        disabled={running}
                        onChange={(e) => setName(e.target.value)}
                        onKeyDown={(e) => e.key === "Enter" && go()}
                      />
                    </Field>
                    <Field
                      label={t("Identifiant", "Identifier")}
                      htmlFor="enroll-id"
                    >
                      <Input
                        id="enroll-id"
                        className="w-40"
                        placeholder={t("facultatif", "optional")}
                        autoComplete="off"
                        value={personId}
                        disabled={running}
                        onChange={(e) => setPersonId(e.target.value)}
                        onKeyDown={(e) => e.key === "Enter" && go()}
                      />
                    </Field>
                  </>
                ) : null}
                <span className="flex-1" />
                <Button
                  size="lg"
                  variant={running ? "outline" : "default"}
                  onClick={go}
                  className="max-sm:w-full"
                >
                  {running ? (
                    <SquareIcon />
                  ) : view.outcome ? (
                    <RotateCcwIcon />
                  ) : (
                    <PlayIcon />
                  )}
                  {running
                    ? t("Arrêter", "Stop")
                    : view.outcome
                      ? t("Recommencer", "Start again")
                      : t("Commencer", "Start")}
                </Button>
              </div>
              {mode === "enroll" ? (
                <div className="flex items-start gap-2 border-t px-3 py-3 text-sm sm:px-4">
                  <InfoIcon className="mt-0.5 size-4 shrink-0 text-muted-foreground" />
                  <span className="text-muted-foreground">
                    <span className="font-medium text-foreground">
                      {t("Enrôlement en cercle", "Circle enrolment")}
                    </span>{" "}
                    {t(
                      "Regardez l'écran, puis tournez lentement la tête dans toutes les directions jusqu'à remplir le cercle.",
                      "Look at the screen, then slowly turn your head in every direction until the circle is full."
                    )}
                  </span>
                </div>
              ) : (
                <div className="border-t p-3 sm:p-4">
                  <Field label={t("Preuve de vivacité", "Liveness proof")}>
                    <LivenessPicker
                      value={liveness}
                      onChange={setLiveness}
                      serviceDefault={health?.liveness}
                      passiveAvailable={!passiveOff}
                      disabled={running}
                    />
                  </Field>
                </div>
              )}
            </Card>

            {/* On desktop, the Result card takes the full height of the demo. */}
            <aside className="flex flex-col gap-4">
              <ResultCard
                view={view}
                threshold={health?.suggested_threshold}
                className="lg:flex-1"
              />
            </aside>

            <TechCard
              view={view}
              health={health}
              device={device}
              onRenewDevice={() => {
                renewDevice()
                // New device: new key, it starts again at the "Nouveau" level.
                void forgetDeviceKey().then(() => getDeviceKey())
              }}
              disabled={running}
            />
          </main>
        </TabsContent>

        <TabsContent value="admin">
          <main className="mx-auto max-w-6xl px-4 py-4">
            <Admin
              active={tab === "admin"}
              site={site}
              onSiteChange={setSite}
              peopleCard={peopleCard}
              peopleVersion={people}
              disabled={running}
              onTokenSaved={refreshPeople}
              onSettingsChanged={() =>
                api
                  .health()
                  .then(setHealth)
                  .catch(() => {})
              }
              onEnroll={(n, id) => {
                if (running) return
                setTab("live")
                changeMode("enroll")
                setName(n)
                setPersonId(id ?? "")
                window.scrollTo({ top: 0 })
              }}
            />
          </main>
        </TabsContent>

        <TabsContent value="monitoring">
          <main className="mx-auto max-w-6xl px-4 py-4">
            <Monitoring active={tab === "monitoring"} />
          </main>
        </TabsContent>
      </Tabs>
    </div>
  )
}

/** A group of controls with its label in small caps. */
function Field({
  label,
  htmlFor,
  className,
  children,
}: {
  label: string
  htmlFor?: string
  className?: string
  children: React.ReactNode
}) {
  return (
    <div className={cn("grid min-w-0 gap-1.5", className)}>
      <label
        htmlFor={htmlFor}
        className="text-xs font-semibold tracking-wider text-muted-foreground uppercase"
      >
        {label}
      </label>
      {children}
    </div>
  )
}

/** FR / EN switch: changes the interface language (and the server's texts). */
function LangSwitch() {
  const t = useT()
  const { lang, setLang } = useLang()
  return (
    <ToggleGroup
      variant="outline"
      size="sm"
      spacing={0}
      value={[lang]}
      onValueChange={(v) => v[0] && setLang(v[0] as Lang)}
      aria-label={t("Langue", "Language")}
    >
      <ToggleGroupItem value="fr" lang="fr" aria-label="Français">
        FR
      </ToggleGroupItem>
      <ToggleGroupItem value="en" lang="en" aria-label="English">
        EN
      </ToggleGroupItem>
    </ToggleGroup>
  )
}

function ThemeButton() {
  const t = useT()
  const { theme, setTheme } = useTheme()
  const next =
    theme === "light" ? "dark" : theme === "dark" ? "system" : "light"
  const Icon =
    theme === "light" ? SunIcon : theme === "dark" ? MoonIcon : MonitorIcon
  const label = {
    light: t("Thème clair", "Light theme"),
    dark: t("Thème sombre", "Dark theme"),
    system: t("Thème du système", "System theme"),
  }[theme]
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <Button
            variant="ghost"
            size="icon"
            aria-label={label}
            onClick={() => setTheme(next)}
          />
        }
      >
        <Icon className={cn("size-4")} />
      </TooltipTrigger>
      <TooltipContent>{label}</TooltipContent>
    </Tooltip>
  )
}

export default App
