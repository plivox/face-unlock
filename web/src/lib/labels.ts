import type {
  LivenessMode,
  Phase,
  Pose,
  RejectReason,
  SessionMode,
  TrustLevel,
  UpdateSkip,
} from "./api"

export const REASONS: Record<RejectReason, string> = {
  timeout: "Temps écoulé",
  liveness_failed: "Mouvement non reconnu",
  inconsistent: "Visage changé en cours de route",
  not_recognized: "Visage inconnu",
  ambiguous: "Reconnaissance incertaine",
  empty_gallery: "Personne n'est enrôlé",
  poses_incomplete: "Positions incomplètes",
  spoof_suspected: "Photo ou écran détecté",
  too_many_attempts: "Trop d'essais",
}

export const OUTCOMES: Record<string, string> = {
  accepted: "Accepté",
  enrolled: "Enrôlé",
  interrupted: "Interrompu",
  ...REASONS,
}

export const POSES: Record<Pose, { label: string }> = {
  left: { label: "Gauche" },
  right: { label: "Droite" },
  up: { label: "Menton levé" },
  down: { label: "Menton baissé" },
}

/** What decides in each mode: requested gesture and role of the passive score. */
export interface LivenessInfo {
  label: string
  description: string
  gesture: "always" | "if_doubt" | null
  passive: "decides" | "watch" | null
}

export const LIVENESS: Record<LivenessMode, LivenessInfo> = {
  challenge: {
    label: "Mouvement",
    description: "Un mouvement de tête est toujours demandé.",
    gesture: "always",
    passive: null,
  },
  shadow: {
    label: "Témoin",
    description: "Mouvement de tête ; le score passif est mesuré sans décider.",
    gesture: "always",
    passive: "watch",
  },
  auto: {
    label: "Auto",
    description: "Score passif ; mouvement de tête seulement en cas de doute.",
    gesture: "if_doubt",
    passive: "decides",
  },
  passive: {
    label: "Passive",
    description: "Score passif seul, aucun geste à faire.",
    gesture: null,
    passive: "decides",
  },
  both: {
    label: "Les deux",
    description: "Mouvement de tête et score passif doivent réussir.",
    gesture: "always",
    passive: "decides",
  },
}

export const SECURITY_EVENTS: Record<string, string> = {
  spoof_suspected: "Images suspectes",
  device_locked: "Appareils bloqués",
  person_locked: "Personnes bloquées",
  blocked_device_attempt: "Essais d'un appareil bloqué",
  blocked_person_attempt: "Essais sur une personne bloquée",
  template_added: "Empreintes récentes ajoutées",
  device_trusted: "Appareils devenus de confiance",
  trust_revoked: "Confiances retirées",
  device_proof_invalid: "Preuves d'appareil refusées",
  person_enrolled: "Personnes enrôlées",
  admin_person_deleted: "Personnes supprimées (administration)",
  admin_site_cleared: "Sites vidés (administration)",
}

export const TRUST_LEVELS: Record<
  TrustLevel,
  { label: string; description: string }
> = {
  new: {
    label: "Nouveau",
    description: "Mouvement de tête à chaque fois.",
  },
  known: {
    label: "Connu",
    description: "Déjà reconnu ici ; mouvement de tête à chaque fois.",
  },
  trusted: {
    label: "De confiance",
    description: "Score passif d'abord ; mouvement seulement s'il est douteux.",
  },
}

/** Why a successful identification did not update the templates. */
export const UPDATE_SKIPS: Record<UpdateSkip, string> = {
  no_head_turn: "pas de mouvement de tête dans cette session",
  low_score: "score pas assez net",
  small_margin: "trop proche d'une autre personne",
  too_soon: "déjà mis à jour il y a moins de 10 minutes",
  far_from_anchors: "trop différent des empreintes d'enrôlement",
  disabled: "mise à jour désactivée",
  unknown_person: "personne introuvable",
}

export function stepsFor(
  mode: SessionMode,
  liveness: LivenessMode
): [Phase, string][] {
  if (mode === "enroll") {
    return [
      ["framing", "Cadrage"],
      ["before", "De face"],
      ["poses", "Cercle"],
      ["done", "Terminé"],
    ]
  }
  const all: [Phase, string][] = [
    ["framing", "Cadrage"],
    ["before", "Vérification"],
    ["challenge", "Mouvement"],
    ["after", "Confirmation"],
    ["done", "Résultat"],
  ]
  // Passive liveness only: never any movement to make.
  return liveness === "passive"
    ? all.filter(([k]) => k !== "challenge" && k !== "after")
    : all
}

export const fmt = (v: number | null | undefined, digits = 2) =>
  v == null
    ? "—"
    : v.toLocaleString("fr-CH", {
        minimumFractionDigits: digits,
        maximumFractionDigits: digits,
      })

export function minutes(seconds: number) {
  const m = Math.ceil(seconds / 60)
  return `${m} min`
}
