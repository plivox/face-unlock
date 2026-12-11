import { useCallback, useState } from "react"

const KEY = "face-demo-device"

function fresh() {
  const bytes = crypto.getRandomValues(new Uint8Array(4))
  return `web-${Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("")}`
}

/**
 * Identifier of this device, kept in the browser. It is only claimed:
 * in production, it must be proven (passkey, device token).
 */
export function useDeviceId() {
  const [id, setId] = useState(() => {
    const saved = localStorage.getItem(KEY)
    if (saved) return saved
    const v = fresh()
    localStorage.setItem(KEY, v)
    return v
  })
  const renew = useCallback(() => {
    const v = fresh()
    localStorage.setItem(KEY, v)
    setId(v)
  }, [])
  return [id, renew] as const
}
