/**
 * This device's key: ECDSA P-256 created by WebCrypto, **non-exportable**.
 * The browser keeps it in IndexedDB; this script can use it to sign, but
 * neither it nor anyone else can read it. The service thus has a random
 * number signed at each session: copying the device identifier is not
 * enough to take advantage of it.
 *
 * WebCrypto only exists on a secure page (HTTPS or localhost); elsewhere,
 * the device is not proven and never gets the lighter mode.
 */

const DB_NAME = "face-demo"
const STORE = "keys"
const ID = "device"

export interface DeviceKey {
  /** Public key `raw` (65 bytes), in base64url. */
  publicKey: string
  /** Signs a text message; IEEE P1363 signature (64 bytes) in base64url. */
  sign(message: string): Promise<string>
}

const ALG = { name: "ECDSA", namedCurve: "P-256" } as const

function b64url(bytes: ArrayBuffer) {
  let s = ""
  for (const b of new Uint8Array(bytes)) s += String.fromCharCode(b)
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "")
}

function request<T>(r: IDBRequest<T>) {
  return new Promise<T>((resolve, reject) => {
    r.onsuccess = () => resolve(r.result)
    r.onerror = () => reject(r.error)
  })
}

async function store(mode: IDBTransactionMode) {
  const open = indexedDB.open(DB_NAME, 1)
  open.onupgradeneeded = () => open.result.createObjectStore(STORE)
  const db = await request(open)
  return db.transaction(STORE, mode).objectStore(STORE)
}

async function wrap(pair: CryptoKeyPair): Promise<DeviceKey> {
  const raw = await crypto.subtle.exportKey("raw", pair.publicKey)
  return {
    publicKey: b64url(raw),
    sign: async (message) =>
      b64url(
        await crypto.subtle.sign(
          { name: "ECDSA", hash: "SHA-256" },
          pair.privateKey,
          new TextEncoder().encode(message)
        )
      ),
  }
}

/** This device's key, created on the first call; `null` outside a secure page. */
export async function getDeviceKey(): Promise<DeviceKey | null> {
  if (!globalThis.crypto?.subtle || !globalThis.indexedDB) return null
  try {
    const saved = (await request((await store("readonly")).get(ID))) as
      CryptoKeyPair | undefined
    if (saved) return wrap(saved)
    // `false`: the private key can never be exported.
    const pair = await crypto.subtle.generateKey(ALG, false, ["sign", "verify"])
    await request((await store("readwrite")).put(pair, ID))
    return wrap(pair)
  } catch {
    return null
  }
}

/** Forgets the key: the next session creates a "nouvel appareil". */
export async function forgetDeviceKey() {
  if (!globalThis.indexedDB) return
  await request((await store("readwrite")).delete(ID))
}
