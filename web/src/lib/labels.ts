import type {
  LivenessMode,
  Phase,
  Pose,
  RejectReason,
  SessionMode,
  TrustLevel,
  UpdateSkip,
} from "./api"
import { numberLocale, type T } from "./i18n"

export const REASONS: Record<RejectReason, T> = {
  timeout: { fr: "Temps écoulé", en: "Time is up" },
  liveness_failed: {
    fr: "Mouvement non reconnu",
    en: "Movement not recognised",
  },
  inconsistent: {
    fr: "Visage changé en cours de route",
    en: "Face changed during the check",
  },
  not_recognized: { fr: "Visage inconnu", en: "Unknown face" },
  ambiguous: { fr: "Reconnaissance incertaine", en: "Uncertain match" },
  empty_gallery: { fr: "Personne n'est enrôlé", en: "Nobody is enrolled" },
  poses_incomplete: { fr: "Positions incomplètes", en: "Positions incomplete" },
  spoof_suspected: {
    fr: "Photo ou écran détecté",
    en: "Photo or screen detected",
  },
  too_many_attempts: { fr: "Trop d'essais", en: "Too many attempts" },
}

export const OUTCOMES: Record<string, T> = {
  accepted: { fr: "Accepté", en: "Accepted" },
  enrolled: { fr: "Enrôlé", en: "Enrolled" },
  interrupted: { fr: "Interrompu", en: "Interrupted" },
  ...REASONS,
}

export const POSES: Record<Pose, { label: T }> = {
  left: { label: { fr: "Gauche", en: "Left" } },
  right: { label: { fr: "Droite", en: "Right" } },
  up: { label: { fr: "Menton levé", en: "Chin up" } },
  down: { label: { fr: "Menton baissé", en: "Chin down" } },
}

/** What decides in each mode: requested gesture and role of the passive score. */
export interface LivenessInfo {
  label: T
  description: T
  gesture: "always" | "if_doubt" | null
  passive: "decides" | "watch" | null
}

export const LIVENESS: Record<LivenessMode, LivenessInfo> = {
  challenge: {
    label: { fr: "Mouvement", en: "Movement" },
    description: {
      fr: "Un mouvement de tête est toujours demandé.",
      en: "A head turn is always asked for.",
    },
    gesture: "always",
    passive: null,
  },
  shadow: {
    label: { fr: "Témoin", en: "Shadow" },
    description: {
      fr: "Mouvement de tête ; le score passif est mesuré sans décider.",
      en: "Head turn; the passive score is measured without deciding.",
    },
    gesture: "always",
    passive: "watch",
  },
  auto: {
    label: { fr: "Auto", en: "Auto" },
    description: {
      fr: "Score passif ; mouvement de tête seulement en cas de doute.",
      en: "Passive score; head turn only when in doubt.",
    },
    gesture: "if_doubt",
    passive: "decides",
  },
  passive: {
    label: { fr: "Passive", en: "Passive" },
    description: {
      fr: "Score passif seul, aucun geste à faire.",
      en: "Passive score alone, no gesture to make.",
    },
    gesture: null,
    passive: "decides",
  },
  both: {
    label: { fr: "Les deux", en: "Both" },
    description: {
      fr: "Mouvement de tête et score passif doivent réussir.",
      en: "Head turn and passive score must both pass.",
    },
    gesture: "always",
    passive: "decides",
  },
}

export const SECURITY_EVENTS: Record<string, T> = {
  spoof_suspected: { fr: "Images suspectes", en: "Suspicious frames" },
  device_locked: { fr: "Appareils bloqués", en: "Devices locked" },
  person_locked: { fr: "Personnes bloquées", en: "People locked" },
  blocked_device_attempt: {
    fr: "Essais d'un appareil bloqué",
    en: "Attempts from a locked device",
  },
  blocked_person_attempt: {
    fr: "Essais sur une personne bloquée",
    en: "Attempts on a locked person",
  },
  template_added: {
    fr: "Empreintes récentes ajoutées",
    en: "Recent templates added",
  },
  device_trusted: {
    fr: "Appareils devenus de confiance",
    en: "Devices that became trusted",
  },
  trust_revoked: { fr: "Confiances retirées", en: "Trust withdrawn" },
  device_proof_invalid: {
    fr: "Preuves d'appareil refusées",
    en: "Device proofs refused",
  },
  person_enrolled: { fr: "Personnes enrôlées", en: "People enrolled" },
  admin_person_deleted: {
    fr: "Personnes supprimées (administration)",
    en: "People deleted (admin)",
  },
  admin_site_cleared: {
    fr: "Sites vidés (administration)",
    en: "Sites cleared (admin)",
  },
}

export const TRUST_LEVELS: Record<TrustLevel, { label: T; description: T }> = {
  new: {
    label: { fr: "Nouveau", en: "New" },
    description: {
      fr: "Mouvement de tête à chaque fois.",
      en: "Head turn every time.",
    },
  },
  known: {
    label: { fr: "Connu", en: "Known" },
    description: {
      fr: "Déjà reconnu ici ; mouvement de tête à chaque fois.",
      en: "Already recognised here; head turn every time.",
    },
  },
  trusted: {
    label: { fr: "De confiance", en: "Trusted" },
    description: {
      fr: "Score passif d'abord ; mouvement seulement s'il est douteux.",
      en: "Passive score first; movement only if it is doubtful.",
    },
  },
}

/** Why a successful identification did not update the templates. */
export const UPDATE_SKIPS: Record<UpdateSkip, T> = {
  no_head_turn: {
    fr: "pas de mouvement de tête dans cette session",
    en: "no head turn in this session",
  },
  low_score: { fr: "score pas assez net", en: "score not clear enough" },
  small_margin: {
    fr: "trop proche d'une autre personne",
    en: "too close to another person",
  },
  too_soon: {
    fr: "déjà mis à jour il y a moins de 10 minutes",
    en: "already updated less than 10 minutes ago",
  },
  far_from_anchors: {
    fr: "trop différent des empreintes d'enrôlement",
    en: "too different from the enrolment templates",
  },
  disabled: { fr: "mise à jour désactivée", en: "update disabled" },
  unknown_person: { fr: "personne introuvable", en: "person not found" },
}

export function stepsFor(
  mode: SessionMode,
  liveness: LivenessMode
): [Phase, T][] {
  if (mode === "enroll") {
    return [
      ["framing", { fr: "Cadrage", en: "Framing" }],
      ["before", { fr: "De face", en: "Frontal" }],
      ["poses", { fr: "Cercle", en: "Circle" }],
      ["done", { fr: "Terminé", en: "Done" }],
    ]
  }
  const all: [Phase, T][] = [
    ["framing", { fr: "Cadrage", en: "Framing" }],
    ["before", { fr: "Vérification", en: "Check" }],
    ["challenge", { fr: "Mouvement", en: "Movement" }],
    ["after", { fr: "Confirmation", en: "Confirmation" }],
    ["done", { fr: "Résultat", en: "Result" }],
  ]
  // Passive liveness only: never any movement to make.
  return liveness === "passive"
    ? all.filter(([k]) => k !== "challenge" && k !== "after")
    : all
}

/** A number in the current language (comma decimals in French). */
export const fmt = (v: number | null | undefined, digits = 2) =>
  v == null
    ? "—"
    : v.toLocaleString(numberLocale(), {
        minimumFractionDigits: digits,
        maximumFractionDigits: digits,
      })

export function minutes(seconds: number) {
  const m = Math.ceil(seconds / 60)
  return `${m} min`
}
