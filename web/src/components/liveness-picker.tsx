import {
  EyeIcon,
  MoveHorizontalIcon,
  ScanFaceIcon,
  ShieldCheckIcon,
  SparklesIcon,
  type LucideIcon,
} from "lucide-react"

import type { LivenessMode } from "@/lib/api"
import { useLang, useT } from "@/lib/i18n"
import { LIVENESS, type LivenessInfo } from "@/lib/labels"
import { cn } from "@/lib/utils"
import { Badge } from "@/components/ui/badge"
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group"

const ICONS: Record<LivenessMode, LucideIcon> = {
  challenge: MoveHorizontalIcon,
  shadow: EyeIcon,
  auto: SparklesIcon,
  passive: ScanFaceIcon,
  both: ShieldCheckIcon,
}

const MODES = Object.keys(LIVENESS) as LivenessMode[]

/** Badges: what decides in this mode. */
export function Factors({ info }: { info: LivenessInfo }) {
  const t = useT()
  const chips: { text: string; strong: boolean }[] = []
  if (info.gesture === "always")
    chips.push({ text: t("Geste", "Gesture"), strong: true })
  if (info.gesture === "if_doubt")
    chips.push({
      text: t("Geste si doute", "Gesture if in doubt"),
      strong: false,
    })
  if (info.passive === "decides")
    chips.push({ text: t("Passif", "Passive"), strong: true })
  if (info.passive === "watch")
    chips.push({ text: t("Passif mesuré", "Passive measured"), strong: false })
  return (
    <span className="flex flex-wrap gap-1">
      {chips.map(({ text, strong }) => (
        <span
          key={text}
          className={cn(
            "rounded-md px-1.5 py-0.5 text-[11px] leading-none font-medium",
            strong
              ? "bg-foreground/8 text-foreground"
              : "border border-dashed text-muted-foreground"
          )}
        >
          {text}
        </span>
      ))}
    </span>
  )
}

/**
 * The five liveness proofs, as cards: icon, name, what the mode does and
 * what decides. One row of five as soon as there is room, otherwise 3 + 2, and
 * 2 + 2 + 1 on phones (the grid follows the width of its container).
 */
export function LivenessPicker({
  value,
  onChange,
  serviceDefault,
  passiveAvailable,
  disabled,
}: {
  value: LivenessMode
  onChange: (m: LivenessMode) => void
  serviceDefault?: LivenessMode
  passiveAvailable: boolean
  disabled: boolean
}) {
  const t = useT()
  const { lang } = useLang()
  return (
    <div className="@container">
      <RadioGroup
        value={value}
        onValueChange={(v) => onChange(v as LivenessMode)}
        disabled={disabled}
        aria-label={t("Preuve de vivacité", "Liveness proof")}
        className="grid-cols-2 @md:grid-cols-6 @2xl:grid-cols-5"
      >
        {MODES.map((mode, i) => {
          const info = LIVENESS[mode]
          const Icon = ICONS[mode]
          const unavailable = mode !== "challenge" && !passiveAvailable
          return (
            <label
              key={mode}
              className={cn(
                i < 3 ? "@md:col-span-2" : "@md:col-span-3",
                i === MODES.length - 1 && "col-span-2",
                "@2xl:col-span-1",
                "group/option relative flex cursor-pointer flex-col gap-1.5 rounded-xl border bg-card p-3 text-sm transition-[background-color,border-color,box-shadow]",
                "hover:bg-muted/50",
                "has-data-checked:border-primary has-data-checked:bg-primary/5 has-data-checked:ring-3 has-data-checked:ring-primary/15",
                "has-focus-visible:ring-3 has-focus-visible:ring-ring/50",
                "has-disabled:cursor-not-allowed has-disabled:opacity-60 has-disabled:hover:bg-card"
              )}
            >
              <div className="mb-1 flex items-start gap-1.5">
                <span className="grid size-8 place-items-center rounded-lg bg-muted text-muted-foreground transition-colors group-has-data-checked/option:bg-primary group-has-data-checked/option:text-primary-foreground">
                  <Icon className="size-4" />
                </span>
                <span className="flex-1" />
                {mode === serviceDefault && (
                  <Badge variant="secondary" className="h-4 px-1.5 text-[10px]">
                    {t("par défaut", "default")}
                  </Badge>
                )}
                <RadioGroupItem
                  value={mode}
                  disabled={unavailable}
                  aria-label={info.label[lang]}
                />
              </div>
              <div className="font-medium">{info.label[lang]}</div>
              <p className="text-xs leading-snug text-muted-foreground">
                {unavailable
                  ? t(
                      "Modèles MiniFASNet absents.",
                      "MiniFASNet models missing."
                    )
                  : info.description[lang]}
              </p>
              <div className="mt-auto pt-1">
                <Factors info={info} />
              </div>
            </label>
          )
        })}
      </RadioGroup>
    </div>
  )
}
