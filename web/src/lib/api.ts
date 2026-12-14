// face-rs API types and calls (see docs/api.md).

export type LivenessMode = "challenge" | "shadow" | "auto" | "passive" | "both"
export type SessionMode = "identify" | "enroll"
export type Phase =
  "framing" | "before" | "challenge" | "after" | "poses" | "done"
export type Dir = "left" | "right"
export type Pose = Dir | "up" | "down"
export type PoseStatus = "pending" | "active" | "done" | "skipped"
export type RejectReason =
  | "timeout"
  | "liveness_failed"
  | "inconsistent"
  | "not_recognized"
  | "ambiguous"
  | "empty_gallery"
  | "poses_incomplete"
  | "spoof_suspected"
  | "too_many_attempts"

export interface Limits {
  window_s: number
  max_device_failures: number
  max_person_failures: number
}

export interface Health {
  status: "ok"
  model_id: string
  /** Inference engine: tract (default) or onnxruntime. */
  engine: string
  suggested_threshold: number
  margin: number
  license: string
  liveness: LivenessMode
  passive_available: boolean
  passive_threshold: number
  passive_frames: number
  limits: Limits
  workers: number
  threads_per_worker: number
  key_id: string
  /** Gallery stored in a database (FACE_UNLOCK_DB), otherwise lost on restart. */
  gallery_persistent: boolean
  /** Session tickets: off (no secret), optional (demo) or required. */
  tickets?: "off" | "optional" | "required"
  trust?: {
    enabled: boolean
    successes: number
    days: number
    spot_check: number
    expiry_days: number
  }
}

export interface PoseState {
  pose: Pose
  status: PoseStatus
}

export interface Progress {
  captures: number
  needed: number
  step?: number
  steps?: number
  dir?: Dir
  armed?: boolean
  poses?: PoseState[]
  hold?: number
  /** Enrolment: ring sectors filled (the first on the right, then
   * clockwise on screen). */
  coverage?: boolean[]
  turn?: number
  tilt?: number
  passive_min?: number
  passive_median?: number
  passive_turn?: number
}

export interface ReadyMsg {
  type: "ready"
  session_id: string
  mode: SessionMode
  site: string
  model_id: string
  threshold: number
  timeout_s: number
  challenge_steps: number
  liveness: LivenessMode
  passive_threshold: number
  passive_frames: number
  /** Requested movements, as offsets from the reference (yaw, pitch). */
  targets: { yaw: number; pitch_up: number; pitch_down: number }
  /** Device proven, and whether it gets the passive score first (trusted device). */
  device?: {
    key_id: string | null
    passive_first: boolean
    spot_check: boolean
  }
}

export type TrustLevel = "new" | "known" | "trusted"

/** What a successful identification changed for this device. */
export interface TrustReport {
  key_id: string
  before: TrustLevel
  level: TrustLevel
  successes: number
  days: number
  needed_successes: number
  needed_days: number
}

/** One of a person's devices, as the demo shows it. */
export interface DeviceTrust {
  key_id: string
  level: TrustLevel
  successes: number
  days: number
  passive_successes: number
  first_seen: number
  last_seen: number
}

export interface FrameMsg {
  type: "frame"
  phase?: Phase
  faces?: number
  face?: {
    box: { x: number; y: number; w: number; h: number }
    landmarks: [number, number][]
  } | null
  yaw?: number | null
  pitch?: number | null
  liveness?: number | null
  quality?: { ok: boolean; issues: string[] } | null
  hint?: string | null
  progress?: Progress
  ms?: number
  busy?: boolean
  error?: string
}

export type ResultMsg =
  | {
      type: "result"
      status: "accepted"
      person: { id: string; name: string }
      score: number
      second_score: number | null
      before_score: number
      after_score: number
      assertion: string
      /** Update of the person's templates after this identification. */
      template_update?: TemplateUpdate
      /** Device proven: its level after this identification. */
      trust?: TrustReport | null
      /** Passive score first (trusted device), or spot check. */
      passive_first?: boolean
      spot_check?: boolean
    }
  | {
      type: "result"
      status: "rejected"
      reason: RejectReason
      text: string
      retry_after_s?: number
    }
  | {
      type: "result"
      status: "enrolled"
      person: { id: string; name: string }
      templates: number
      poses: Pose[]
    }

export type ServerMsg =
  | ReadyMsg
  | FrameMsg
  | ResultMsg
  | { type: "error"; detail: string }
  | { type: "device_challenge"; nonce: string }
  | { type: "challenge"; step: number; dir: Dir; text: string }
  | { type: "step_done"; step: number }
  | { type: "pose_done"; pose: Pose }
  | { type: "pose_skipped"; pose: Pose }

export interface Person {
  person_id: string
  name: string
  /** Enrolment templates. */
  templates: number
  /** Recent templates, added after confident identifications. */
  recent: number
  /** Proven devices of this person, with their trust level. */
  devices?: DeviceTrust[]
}

export type UpdateSkip =
  | "no_head_turn"
  | "low_score"
  | "small_margin"
  | "too_soon"
  | "far_from_anchors"
  | "disabled"
  | "unknown_person"

export type TemplateUpdate =
  | { status: "added"; recent: number; replaced: boolean; anchor: number }
  | { status: "skipped"; reason: UpdateSkip }

export interface HistogramData {
  counts: number[]
  sum: number
  count: number
}

export interface Stats {
  liveness: LivenessMode
  passive_threshold: number
  limits: Limits
  sessions: { mode: string; liveness: string; outcome: string; count: number }[]
  security_events: Record<string, number>
  passive_scores: {
    buckets: number[]
    front: Partial<Record<"accepted" | "not_accepted", HistogramData>>
    turn: Partial<Record<"accepted" | "not_accepted", HistogramData>>
  }
  devices: {
    site: string
    device: string
    sessions: number
    accepted: number
    spoof_suspected: number
    passive_median?: number
    passive_p10?: number
  }[]
  blocked: {
    kind: "device" | "person"
    site: string
    id: string
    retry_after_s: number
  }[]
}

export class HttpError extends Error {
  status: number
  /** The service's error body, `{ detail, field? }`, when there is one. */
  body: { detail?: string; field?: string } | null
  constructor(
    status: number,
    message: string,
    body: { detail?: string; field?: string } | null = null
  ) {
    super(message)
    this.status = status
    this.body = body
  }
}

async function getJson<T>(url: string, init?: RequestInit): Promise<T> {
  const r = await fetch(url, init)
  if (!r.ok) {
    const body = await r.json().catch(() => null)
    throw new HttpError(r.status, `${r.status} ${r.statusText}`, body)
  }
  return r.json() as Promise<T>
}

/** Decision settings that can change while the service runs. */
export interface Settings {
  threshold: number
  margin: number
  liveness: LivenessMode
  passive_threshold: number
  passive_frames: number
  challenge_steps: number
}

/** `GET /v1/admin/settings`: in use, at startup, saved or not. */
export interface SettingsReport {
  settings: Settings
  startup: Settings
  saved: boolean
  persistent: boolean
}

/** A site, with its counts (`GET /v1/admin/sites`). */
export interface SiteInfo {
  site: string
  people: number
  templates: number
  recent: number
  devices: number
  trusted_devices: number
}

export interface ModelFile {
  file: string
  present: boolean
  size_bytes: number | null
}

/** Download of a published model, since the service started. */
export interface ModelDownload {
  state: "running" | "done" | "failed"
  received_bytes: number
  total_bytes: number
  error: string | null
}

/** A catalogue model (models/catalog.json), published as an OCI package. */
export interface CatalogModel {
  file: string
  role: "detector" | "recognizer" | "liveness"
  license: string
  description: string
  /** `ghcr.io/plivox/face-unlock/<package>` */
  package: string
  /** Pinned version; null until it is published. */
  version: string | null
  digest: string | null
  present: boolean
  size_bytes: number | null
  download: ModelDownload | null
}

/** The service's models (`GET /v1/admin/models`). */
export interface ModelsInfo {
  engine: string
  workers: number
  threads_per_worker: number
  active: {
    name: string
    file: string
    model_id: string
    license: string
    threshold: number
    default_threshold: number
    margin: number
  }
  detector: ModelFile
  passive_liveness: {
    available: boolean
    threshold: number
    frames: number
    models: (ModelFile & { crop_scale: number })[]
  }
  recognizers: (ModelFile & {
    name: string
    license: string
    default_threshold: number
    active: boolean
  })[]
  catalog: CatalogModel[]
}

/** Administrator token for this tab (entered in "Surveillance" or "Administration"). */
export const ADMIN_TOKEN_KEY = "face-admin-token"

/** Call to the administration API, with the token if it has been entered. */
function admin<T>(method: string, path: string, body?: unknown) {
  const token = sessionStorage.getItem(ADMIN_TOKEN_KEY)
  const headers: Record<string, string> = token
    ? { Authorization: `Bearer ${token}` }
    : {}
  if (body !== undefined) headers["Content-Type"] = "application/json"
  return getJson<T>(path, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
  })
}

const q = (site: string) => `site=${encodeURIComponent(site)}`
const id = (s: string) => encodeURIComponent(s)

export const api = {
  health: () => getJson<Health>("/health"),
  sites: () => admin<{ sites: SiteInfo[] }>("GET", "/v1/admin/sites"),
  models: () => admin<ModelsInfo>("GET", "/v1/admin/models"),
  settings: () => admin<SettingsReport>("GET", "/v1/admin/settings"),
  updateSettings: (patch: Partial<Settings>) =>
    admin<SettingsReport>("PATCH", "/v1/admin/settings", patch),
  resetSettings: () => admin<SettingsReport>("DELETE", "/v1/admin/settings"),
  downloadModel: (file: string) =>
    admin<{ file: string; download: ModelDownload }>(
      "POST",
      `/v1/admin/models/${id(file)}/download`
    ),
  gallery: (site: string) =>
    admin<{ site: string; people: Person[] }>(
      "GET",
      `/v1/admin/people?${q(site)}`
    ),
  clearGallery: (site: string) =>
    admin<{ deleted_people: number; deleted_devices: number }>(
      "DELETE",
      `/v1/admin/people?${q(site)}`
    ),
  deletePerson: (site: string, personId: string) =>
    admin<{ deleted: boolean; deleted_devices: number }>(
      "DELETE",
      `/v1/admin/people/${id(personId)}?${q(site)}`
    ),
  revokeTrust: (site: string, personId: string, keyId: string) =>
    admin<{ revoked: boolean }>(
      "DELETE",
      `/v1/admin/people/${id(personId)}/devices/${id(keyId)}?${q(site)}`
    ),
  forgetRecent: (site: string, personId: string) =>
    admin<{ removed: number }>(
      "DELETE",
      `/v1/admin/people/${id(personId)}/recent?${q(site)}`
    ),
  stats: (token?: string) =>
    getJson<Stats>(
      "/v1/stats",
      token ? { headers: { Authorization: `Bearer ${token}` } } : undefined
    ),
}

export function liveUrl() {
  const proto = location.protocol === "https:" ? "wss" : "ws"
  return `${proto}://${location.host}/v1/live`
}

/** Payload of an assertion `face1.<payload>.<signature>` (without verifying the signature). */
export function decodeAssertion(token: string): Record<string, unknown> | null {
  try {
    const part = token.split(".")[1].replace(/-/g, "+").replace(/_/g, "/")
    const bytes = Uint8Array.from(atob(part), (c) => c.charCodeAt(0))
    return JSON.parse(new TextDecoder().decode(bytes))
  } catch {
    return null
  }
}
