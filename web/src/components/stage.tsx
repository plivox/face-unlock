import { useEffect, useRef, type RefObject } from "react"
import { CheckIcon, ShieldAlertIcon } from "lucide-react"

import { cn } from "@/lib/utils"
import { useLang, useT, type Lang } from "@/lib/i18n"
import { minutes, REASONS } from "@/lib/labels"
import type { LiveView } from "@/hooks/use-live-session"
import { FaceRing, type RingCenter } from "@/components/face-ring"

interface StageProps {
  videoRef: RefObject<HTMLVideoElement | null>
  cameraActive: boolean
  cameraError: string | null
  view: LiveView
  passiveThreshold: number
  idleText: string
}

export function Stage({
  videoRef,
  cameraActive,
  cameraError,
  view,
  passiveThreshold,
  idleText,
}: StageProps) {
  const t = useT()
  const { lang } = useLang()
  const overlay = useRef<HTMLCanvasElement>(null)
  const frame = view.frame
  const running = view.status === "running" || view.status === "connecting"

  // Face landmarks, in the coordinate frame of the sent image (640 px wide).
  useEffect(() => {
    const c = overlay.current
    const video = videoRef.current
    if (!c) return
    const w = 640
    const h = video?.videoWidth
      ? Math.round((w * video.videoHeight) / video.videoWidth)
      : 360
    c.width = w
    c.height = h
    const g = c.getContext("2d")!
    g.clearRect(0, 0, w, h)
    if (!running || !frame?.face) return
    g.fillStyle = "rgba(255,213,74,.95)"
    g.strokeStyle = "rgba(0,0,0,.55)"
    g.lineWidth = 1.5
    for (const [x, y] of frame.face.landmarks) {
      g.beginPath()
      g.arc(x, y, 3.6, 0, 7)
      g.fill()
      g.stroke()
    }
  }, [frame, running, videoRef])

  const quality =
    frame?.faces === 1 && frame.quality?.ok
      ? "good"
      : (frame?.faces ?? 0) >= 1
        ? "warn"
        : "none"
  const liveness = running ? frame?.liveness : null
  const outcome = view.outcome ? describe(view.outcome, lang) : null
  const center: RingCenter = outcome
    ? outcome.ok
      ? "ok"
      : "bad"
    : !cameraActive && !cameraError
      ? "camera"
      : null

  return (
    <div className="relative aspect-[3/4] overflow-hidden rounded-xl bg-neutral-950 sm:aspect-video">
      <video
        ref={videoRef}
        autoPlay
        playsInline
        muted
        className="absolute inset-0 size-full -scale-x-100 object-cover"
      />
      <canvas
        ref={overlay}
        className="absolute inset-0 size-full -scale-x-100 object-cover"
      />

      <FaceRing view={view} quality={quality} center={center} />

      {cameraError && !outcome && (
        <div className="absolute inset-0 grid place-items-center p-6 text-center text-neutral-300">
          <div className="flex max-w-xs flex-col items-center gap-2">
            <ShieldAlertIcon className="size-10 text-amber-400" />
            <p className="text-sm">{cameraError}</p>
          </div>
        </div>
      )}

      {liveness != null && (
        <div
          className={cn(
            "absolute top-3 left-3 rounded-full px-2.5 py-1 text-xs font-semibold text-white tabular-nums backdrop-blur",
            liveness >= passiveThreshold
              ? "bg-emerald-700/90"
              : liveness >= 0.5
                ? "bg-amber-700/90"
                : "bg-red-700/90"
          )}
          title={t(
            "Vivacité passive (MiniFASNet) : probabilité d'un visage réel",
            "Passive liveness (MiniFASNet): probability of a real face"
          )}
        >
          {t(
            `Vivacité ${Math.round(liveness * 100)} %`,
            `Liveness ${Math.round(liveness * 100)}%`
          )}
        </div>
      )}

      {view.flash > 0 && (
        <div
          key={view.flash}
          className="pointer-events-none absolute top-1/2 left-1/2 grid size-24 -translate-1/2 animate-[pop_.7s_ease-out_forwards] place-items-center rounded-full bg-emerald-600 text-white shadow-xl"
          aria-hidden
        >
          <CheckIcon className="size-13" strokeWidth={2.6} />
        </div>
      )}

      {/* Instruction, or result below the ring */}
      <div
        className={cn(
          "absolute inset-x-0 bottom-0 px-4 pt-8 pb-4 text-center text-white",
          !outcome && "bg-gradient-to-t from-black/75 to-transparent"
        )}
        role={outcome ? "status" : undefined}
      >
        <p
          className="text-lg font-semibold tracking-tight text-balance [text-shadow:0_1px_3px_rgba(0,0,0,.4)] sm:text-2xl"
          aria-live="polite"
        >
          {outcome ? outcome.title : view.instruction || idleText}
        </p>
        {outcome ? (
          <p
            className={cn(
              "mx-auto mt-1 max-w-md text-sm sm:text-base",
              outcome.ok ? "text-emerald-400" : "text-neutral-300"
            )}
          >
            {outcome.text}
          </p>
        ) : view.sub ? (
          <p className="mt-0.5 text-sm opacity-80">{view.sub}</p>
        ) : (
          !cameraActive &&
          !cameraError && (
            <p className="mt-0.5 text-sm opacity-70">
              {t(
                "La caméra s'allumera au démarrage.",
                "The camera will turn on when you start."
              )}
            </p>
          )
        )}
      </div>
    </div>
  )
}

/** The result message: title, text, and whether it succeeded. */
function describe(outcome: NonNullable<LiveView["outcome"]>, lang: Lang) {
  const t = (fr: string, en: string) => (lang === "fr" ? fr : en)
  if (outcome.type === "error") {
    return {
      ok: false,
      title: t("Session refusée", "Session refused"),
      text: outcome.detail,
    }
  }
  if (outcome.status === "accepted") {
    return {
      ok: true,
      title: t(
        `Bonjour ${outcome.person.name}`,
        `Hello ${outcome.person.name}`
      ),
      text: t("Identité confirmée", "Identity confirmed"),
    }
  }
  if (outcome.status === "enrolled") {
    return {
      ok: true,
      title: t(
        `${outcome.person.name} enrôlé·e`,
        `${outcome.person.name} enrolled`
      ),
      text: t(
        `${outcome.templates} empreintes enregistrées. Vous pouvez maintenant vous identifier.`,
        `${outcome.templates} templates saved. You can now identify yourself.`
      ),
    }
  }
  return {
    ok: false,
    title:
      REASONS[outcome.reason]?.[lang] ?? t("Non reconnu", "Not recognised"),
    text:
      outcome.text +
      (outcome.retry_after_s
        ? t(
            ` Réessayez dans ${minutes(outcome.retry_after_s)}.`,
            ` Try again in ${minutes(outcome.retry_after_s)}.`
          )
        : ""),
  }
}
