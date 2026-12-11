import { useCallback, useEffect, useRef, useState, type RefObject } from "react"

import {
  liveUrl,
  type FrameMsg,
  type LivenessMode,
  type Phase,
  type Pose,
  type PoseState,
  type ReadyMsg,
  type RejectReason,
  type ResultMsg,
  type ServerMsg,
  type SessionMode,
} from "@/lib/api"
import type { DeviceKey } from "@/lib/device-key"
import { currentLang, tr } from "@/lib/i18n"

const MIN_INTERVAL_MS = 66 // at most 15 frames per second
const SEND_WIDTH = 640
const POSE_ORDER: Pose[] = ["left", "right", "up", "down"]

export interface SessionOptions {
  mode: SessionMode
  site: string
  device: string
  name?: string
  /** Enrolment: the person's identifier in the application (employee number…). */
  personId?: string
  /** Enrolment outside the demo: administrator token. */
  adminToken?: string
  liveness?: LivenessMode
  /** Device key, to prove it is the device it claims to be. */
  deviceKey?: DeviceKey | null
  /** Called at the end of the session (result or session rejection). */
  onOutcome?: (o: Outcome) => void
}

export type Outcome = ResultMsg | { type: "error"; detail: string }

export interface LiveView {
  status: "idle" | "connecting" | "running" | "done"
  mode: SessionMode
  phase: Phase | null
  arrow: Pose | null
  instruction: string
  sub: string
  /** Bar under the instruction: held pose or captures, from 0 to 1. */
  bar: number | null
  poses: PoseState[] | null
  frame: FrameMsg | null
  ready: ReadyMsg | null
  outcome: Outcome | null
  frames: number
  ms: number
  /** Incremented on each successful movement (animation). */
  flash: number
  /** Step at which the session was rejected. */
  failedAt: Phase | null
  /** A head turn was requested (otherwise, the step was skipped). */
  challenged: boolean
}

const initial: LiveView = {
  status: "idle",
  mode: "identify",
  phase: null,
  arrow: null,
  instruction: "",
  sub: "",
  bar: null,
  poses: null,
  frame: null,
  ready: null,
  outcome: null,
  frames: 0,
  ms: 0,
  flash: 0,
  failedAt: null,
  challenged: false,
}

function reduce(v: LiveView, msg: ServerMsg): LiveView {
  switch (msg.type) {
    case "ready":
      return {
        ...v,
        status: "running",
        ready: msg,
        phase: "framing",
        instruction: tr(
          "Placez votre visage dans l'ovale",
          "Place your face in the oval"
        ),
        sub: tr("Regardez l'écran", "Look at the screen"),
      }
    case "error":
      return { ...v, status: "done", outcome: msg, arrow: null, bar: null }
    case "challenge":
      return {
        ...v,
        challenged: true,
        phase: "challenge",
        arrow: msg.dir,
        instruction: msg.text,
        bar: 0,
      }
    case "step_done":
      return {
        ...v,
        arrow: null,
        bar: null,
        flash: v.flash + 1,
        instruction: tr(
          "Bien ! Regardez à nouveau l'écran",
          "Good! Look at the screen again"
        ),
        sub: "",
      }
    // The ring already fills on screen: no extra animation.
    // `device_challenge` is handled separately: the signature is sent before `ready`.
    case "pose_done":
    case "pose_skipped":
    case "device_challenge":
      return v
    case "result":
      return {
        ...v,
        status: "done",
        phase: "done",
        failedAt: msg.status === "rejected" ? failedStep(v, msg.reason) : null,
        outcome: msg,
        arrow: null,
        bar: null,
        instruction: "",
        sub: "",
      }
    case "frame":
      return onFrame(v, msg)
  }
}

// Rejections decided over the whole session land on "Résultat";
// the others, on the current step.
const DECIDED_AT_END = new Set<RejectReason>([
  "not_recognized",
  "ambiguous",
  "empty_gallery",
  "inconsistent",
  "poses_incomplete",
])

function failedStep(v: LiveView, reason: RejectReason): Phase {
  return DECIDED_AT_END.has(reason) ? "done" : (v.phase ?? "framing")
}

function onFrame(v: LiveView, msg: FrameMsg): LiveView {
  const next: LiveView = { ...v, frame: msg }
  if (msg.ms) {
    next.frames = v.frames + 1
    next.ms = v.ms + msg.ms
  }
  const p = msg.progress
  if (!msg.phase || !p) return next
  // The last frame may already announce "done": we keep the actual step
  // to know where a rejection landed.
  if (msg.phase !== "done") next.phase = msg.phase
  if (p.poses) next.poses = p.poses
  const ofSteps =
    p.steps && p.steps > 1
      ? tr(
          `Mouvement ${(p.step ?? 0) + 1} sur ${p.steps}`,
          `Movement ${(p.step ?? 0) + 1} of ${p.steps}`
        )
      : ""
  if (msg.phase === "challenge") {
    if (p.armed === false) {
      // Between two movements: back to the centre.
      Object.assign(next, {
        arrow: null,
        bar: null,
        instruction:
          msg.hint || tr("Revenez face à l'écran", "Face the screen again"),
        sub: ofSteps,
      })
    } else if (p.dir) {
      // As for the positions: the bar follows the movement, then the held pose.
      const yaw = v.ready?.targets?.yaw
      const turn = (p.dir === "left" ? 1 : -1) * (p.turn ?? 0)
      const reach = yaw ? Math.min(1, Math.max(0, turn / yaw)) : 0
      Object.assign(next, {
        arrow: p.dir,
        bar: 0.6 * reach + 0.4 * (p.hold ?? 0),
        instruction: msg.hint || v.instruction,
        sub: ofSteps,
      })
    }
  } else if (msg.phase === "poses") {
    const coverage = p.coverage ?? []
    const filled = coverage.filter(Boolean).length
    Object.assign(next, {
      arrow: null,
      bar: coverage.length ? filled / coverage.length : 0,
      instruction: msg.hint || v.instruction,
      sub: coverage.length
        ? tr(
            `Cercle rempli à ${Math.round((100 * filled) / coverage.length)} %`,
            `Circle ${Math.round((100 * filled) / coverage.length)}% full`
          )
        : "",
    })
  } else {
    const counting =
      p.needed > 0 &&
      (v.mode === "enroll" || msg.phase === "before" || msg.phase === "after")
    Object.assign(next, {
      arrow: null,
      bar: counting ? p.captures / p.needed : null,
      instruction:
        msg.hint ||
        (msg.phase === "framing"
          ? tr(
              "Placez votre visage dans l'ovale",
              "Place your face in the oval"
            )
          : tr("Ne bougez pas…", "Hold still…")),
      sub:
        counting && v.mode === "enroll"
          ? tr(
              `De face : ${p.captures} sur ${p.needed}`,
              `Frontal: ${p.captures} of ${p.needed}`
            )
          : "",
    })
  }
  return next
}

/** Authentication or enrolment session over the /v1/live WebSocket. */
export function useLiveSession(videoRef: RefObject<HTMLVideoElement | null>) {
  const [view, setView] = useState<LiveView>(initial)
  const ws = useRef<WebSocket | null>(null)
  const lastSent = useRef(0)
  const canvas = useRef<HTMLCanvasElement | null>(null)

  // One frame at a time: the next one is sent on the server's reply, at most every 66 ms.
  const sendFrame = useCallback(() => {
    const send = async () => {
      const socket = ws.current
      const video = videoRef.current
      if (
        !socket ||
        socket.readyState !== WebSocket.OPEN ||
        !video ||
        !video.videoWidth
      )
        return
      const wait = MIN_INTERVAL_MS - (performance.now() - lastSent.current)
      if (wait > 0) {
        setTimeout(send, wait)
        return
      }
      lastSent.current = performance.now()
      const c = (canvas.current ??= document.createElement("canvas"))
      c.width = SEND_WIDTH
      c.height = Math.round((SEND_WIDTH * video.videoHeight) / video.videoWidth)
      c.getContext("2d")!.drawImage(video, 0, 0, c.width, c.height)
      const blob = await new Promise<Blob | null>((r) =>
        c.toBlob(r, "image/jpeg", 0.8)
      )
      if (blob && ws.current === socket && socket.readyState === WebSocket.OPEN)
        socket.send(await blob.arrayBuffer())
    }
    void send()
  }, [videoRef])

  const close = useCallback(() => {
    const socket = ws.current
    ws.current = null
    if (socket) {
      socket.onclose = null
      socket.onmessage = null
      socket.close()
    }
  }, [])

  const start = useCallback(
    (opts: SessionOptions) => {
      close()
      setView({
        ...initial,
        status: "connecting",
        mode: opts.mode,
        phase: "framing",
        instruction: tr("Connexion…", "Connecting…"),
        poses:
          opts.mode === "enroll"
            ? POSE_ORDER.map((pose) => ({ pose, status: "pending" }))
            : null,
      })
      const socket = new WebSocket(liveUrl())
      socket.binaryType = "arraybuffer"
      ws.current = socket
      socket.onopen = () =>
        socket.send(
          JSON.stringify({
            type: "hello",
            site: opts.site,
            device: opts.device,
            mode: opts.mode,
            name: opts.name,
            person_id: opts.mode === "enroll" ? opts.personId : undefined,
            admin_token: opts.mode === "enroll" ? opts.adminToken : undefined,
            liveness: opts.mode === "identify" ? opts.liveness : undefined,
            device_key: opts.deviceKey?.publicKey,
            // Instructions and messages from the service in the interface language.
            lang: currentLang(),
          })
        )
      socket.onmessage = (e) => {
        const msg = JSON.parse(e.data as string) as ServerMsg
        if (msg.type === "device_challenge") {
          // Prove the device: sign the random nonce with its key.
          void opts.deviceKey
            ?.sign(`face1-device|${opts.site}|${msg.nonce}`)
            .then((signature) =>
              socket.send(JSON.stringify({ type: "device_proof", signature }))
            )
          return
        }
        setView((v) => reduce(v, msg))
        if (msg.type === "ready" || msg.type === "frame") sendFrame()
        if (msg.type === "result" || msg.type === "error") {
          close()
          opts.onOutcome?.(msg)
        }
      }
      socket.onclose = () => {
        if (ws.current !== socket) return
        ws.current = null
        setView((v) => ({
          ...v,
          status: "idle",
          arrow: null,
          bar: null,
          instruction: tr("Connexion fermée", "Connection closed"),
          sub: "",
        }))
      }
    },
    [close, sendFrame]
  )

  const stop = useCallback(() => {
    close()
    setView((v) => ({
      ...v,
      status: "idle",
      phase: null,
      arrow: null,
      bar: null,
      frame: null,
      instruction: tr("Arrêté", "Stopped"),
      sub: "",
    }))
  }, [close])

  const reset = useCallback(
    (mode: SessionMode) => setView({ ...initial, mode }),
    []
  )

  useEffect(() => close, [close])

  return { view, start, stop, reset }
}
