import { useId } from "react"
import { CheckIcon, VideoIcon, XIcon } from "lucide-react"

import type { Pose } from "@/lib/api"
import { cn } from "@/lib/utils"
import type { LiveView } from "@/hooks/use-live-session"

// 100 × 100 square coordinate frame, centred in the video (the face sits inside).
const CX = 50
const CY = 48
const HOLE = 29 // radius of the ring hole where the face is visible
const R_IN = 33 // where the strokes start
const LEN = 3.5 // length at rest
const BOOST = 3.5 // maximum lengthening, on the side the head is turned
const TICKS = 60

// Angle (degrees, clockwise from the right of the screen) of each position.
// The video is mirrored: the person's left is on the left of the screen.
const SECTOR: Record<Pose, number> = { right: 0, down: 90, left: 180, up: 270 }
const HALF_SECTOR = 45

const DEFAULT_TARGETS = { yaw: 0.2, pitch_up: 0.04, pitch_down: 0.06 }

type Tone = "rest" | "warn" | "good" | "fill" | "done" | "bad"

const TONES: Record<Tone, string> = {
  rest: "stroke-white/40",
  warn: "stroke-amber-300/85",
  good: "stroke-white/80",
  fill: "stroke-emerald-300",
  done: "stroke-emerald-400",
  bad: "stroke-red-400",
}

/** What is shown in the centre of the ring, in place of the face. */
export type RingCenter = "camera" | "ok" | "bad" | null

const diff = (a: number, b: number) =>
  Math.abs(((((a - b) % 360) + 540) % 360) - 180)
const rad = (deg: number) => (deg * Math.PI) / 180

/**
 * Ring of strokes around the face:
 * - the strokes lengthen on the side the head is turned;
 * - enrolment: each sector the head has reached far enough turns green,
 *   until the ring is full (no arrow: the instruction says where to go next);
 * - identification challenge: only the requested quarter stays visible; it
 *   fills in green from the centre, as the movement progresses and then as the
 *   pose is held;
 * - during the frontal captures, the green goes round from the top;
 * - while waiting, a camera in the centre; after the result, the whole ring in
 *   green (or red) around a tick (or a cross).
 */
export function FaceRing({
  view,
  quality,
  center = null,
}: {
  view: LiveView
  quality: "good" | "warn" | "none"
  center?: RingCenter
}) {
  // useId may contain « » or :, which url(#…) rejects.
  const mask = `ring-${useId().replace(/[^\w-]/g, "")}`
  const running = view.status === "running" || view.status === "connecting"
  const p = running ? view.frame?.progress : undefined
  const t = view.ready?.targets ?? DEFAULT_TARGETS

  // Head direction on screen, normalised by the requested movement.
  let head: { angle: number; mag: number } | null = null
  if (p?.turn != null && p?.tilt != null) {
    const x = -p.turn / t.yaw
    const y = p.tilt / (p.tilt < 0 ? t.pitch_up : t.pitch_down)
    const mag = Math.min(1, Math.hypot(x, y))
    if (mag > 0.15) {
      head = { angle: ((Math.atan2(y, x) * 180) / Math.PI + 360) % 360, mag }
    }
  }

  // Enrolment: the ring sectors (the first on the right, clockwise).
  const coverage =
    running && view.phase === "poses" ? (p?.coverage ?? null) : null
  const step = coverage ? 360 / coverage.length : 0
  const sectorOf = (a: number) =>
    coverage ? Math.round(a / step) % coverage.length : -1

  // Challenge: the requested quarter.
  const challenge =
    running && view.phase === "challenge" && view.arrow
      ? { angle: SECTOR[view.arrow], fill: view.bar ?? 0 }
      : null
  const sweep = running && !coverage && !challenge ? view.bar : null

  const rest: Tone = !running
    ? "rest"
    : quality === "good"
      ? "good"
      : quality === "warn"
        ? "warn"
        : "rest"

  const ticks = Array.from({ length: TICKS }, (_, i) => {
    const angle = (i * 360) / TICKS - 90
    const a = (angle + 360) % 360
    let tone: Tone = rest
    if (center === "ok") {
      tone = "done"
    } else if (center === "bad") {
      tone = "bad"
    } else if (coverage) {
      if (coverage[sectorOf(a)]) tone = "done"
    } else if (challenge) {
      if (diff(a, challenge.angle) <= HALF_SECTOR * challenge.fill)
        tone = "fill"
    } else if (sweep != null && i / TICKS < sweep) {
      tone = "done"
    }
    const lobe = head ? Math.max(0, Math.cos(rad(diff(a, head.angle)))) ** 6 : 0
    const len = LEN + BOOST * (head?.mag ?? 0) * lobe
    if (tone === rest && lobe * (head?.mag ?? 0) > 0.5) tone = "good"
    // During the challenge, only the quarter to turn the head towards is kept.
    const hidden = !!challenge && diff(a, challenge.angle) > HALF_SECTOR
    const c = Math.cos(rad(angle))
    const s = Math.sin(rad(angle))
    return { c, s, len, tone, hidden, key: i }
  })

  // While waiting and after the result, the text sits below the ring:
  // the ring shrinks a little and moves up.
  const compact = center !== null
  const frame = compact
    ? `translate(${CX} 40) scale(0.8) translate(${-CX} ${-CY})`
    : undefined

  return (
    <svg
      className="pointer-events-none absolute inset-0 size-full overflow-visible"
      viewBox="0 0 100 100"
      preserveAspectRatio="xMidYMid meet"
      aria-hidden
    >
      <defs>
        <mask
          id={mask}
          maskUnits="userSpaceOnUse"
          x="-200"
          y="-200"
          width="500"
          height="500"
        >
          <rect x="-200" y="-200" width="500" height="500" fill="white" />
          <circle cx={CX} cy={CY} r={HOLE} fill="black" transform={frame} />
        </mask>
      </defs>
      <rect
        x="-200"
        y="-200"
        width="500"
        height="500"
        className={cn(
          "transition-[fill] duration-300",
          center === "ok" || center === "bad"
            ? "fill-neutral-950"
            : running
              ? "fill-black/55"
              : "fill-black/30"
        )}
        mask={`url(#${mask})`}
      />
      <g transform={frame}>
        {center && (
          <g>
            <circle
              cx={CX}
              cy={CY}
              r={HOLE}
              className={cn(
                "transition-[fill] duration-300",
                center === "camera" && "fill-neutral-900",
                center === "ok" && "fill-emerald-950",
                center === "bad" && "fill-red-950"
              )}
            />
            {center === "camera" ? (
              <VideoIcon
                x={CX - 6}
                y={CY - 6}
                width={12}
                height={12}
                strokeWidth={1.5}
                className="stroke-neutral-400"
              />
            ) : (
              <>
                <circle
                  cx={CX}
                  cy={CY}
                  r={11}
                  className={cn(
                    "origin-center animate-[pop-in_.35s_ease-out] [transform-box:fill-box]",
                    center === "ok" ? "fill-emerald-500" : "fill-red-500"
                  )}
                />
                {center === "ok" ? (
                  <CheckIcon
                    x={CX - 6.5}
                    y={CY - 6.5}
                    width={13}
                    height={13}
                    strokeWidth={3}
                    className="stroke-neutral-950"
                  />
                ) : (
                  <XIcon
                    x={CX - 6.5}
                    y={CY - 6.5}
                    width={13}
                    height={13}
                    strokeWidth={3}
                    className="stroke-white"
                  />
                )}
              </>
            )}
          </g>
        )}
        {ticks.map(({ c, s, len, tone, hidden, key }) => (
          <line
            key={key}
            x1={CX + R_IN * c}
            y1={CY + R_IN * s}
            x2={CX + (R_IN + len) * c}
            y2={CY + (R_IN + len) * s}
            strokeWidth="3"
            strokeLinecap="round"
            vectorEffect="non-scaling-stroke"
            className={cn(
              "transition-[stroke,opacity] duration-300",
              TONES[tone],
              hidden && "opacity-0"
            )}
          />
        ))}
      </g>
    </svg>
  )
}
