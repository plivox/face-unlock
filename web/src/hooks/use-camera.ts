import { useCallback, useEffect, useRef, useState } from "react"

/** Front camera, switched on when first needed and kept between sessions. */
export function useCamera() {
  const videoRef = useRef<HTMLVideoElement>(null)
  const streamRef = useRef<MediaStream | null>(null)
  const [active, setActive] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const ensure = useCallback(async () => {
    const video = videoRef.current
    if (!video) return false
    if (streamRef.current) return true
    if (!navigator.mediaDevices?.getUserMedia) {
      setError(
        "Ce navigateur ne donne pas accès à la caméra. Sur un téléphone, ouvrez la page en HTTPS."
      )
      return false
    }
    try {
      const stream = await navigator.mediaDevices.getUserMedia({
        video: {
          facingMode: "user",
          width: { ideal: 1280 },
          height: { ideal: 720 },
        },
        audio: false,
      })
      streamRef.current = stream
      video.srcObject = stream
      await new Promise<void>((resolve) => {
        if (video.readyState >= 1) resolve()
        else video.onloadedmetadata = () => resolve()
      })
      await video.play().catch(() => {})
      setError(null)
      setActive(true)
      return true
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e)
      setError(`${msg}. Autorisez la caméra pour ce site, puis réessayez.`)
      return false
    }
  }, [])

  useEffect(
    () => () => {
      streamRef.current?.getTracks().forEach((t) => t.stop())
    },
    []
  )

  return { videoRef, ensure, active, error }
}
