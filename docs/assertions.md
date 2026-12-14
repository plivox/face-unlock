# Verifying assertions

When an identification succeeds, the service returns an **assertion**: a short token signed with Ed25519. The client passes it to your application's backend, which verifies it before opening the person's session. The service never talks to your backend directly.

## Format

`face1.<payload>.<signature>`, in base64url without padding. The Ed25519 signature covers `face1.<payload>`. The public key is served by `GET /v1/keys` (`public_key`, the raw 32-byte key in base64url, with its `kid`).

The payload is a JSON object:

| Claim | Meaning |
|---|---|
| `iss`, `aud` | `face-rs`, `kiosk` |
| `kid` | ID of the signing key |
| `sub` | the person's ID (`person_id` given at enrolment, or `p001`, `p002`…) |
| `site`, `device` | where the session ran |
| `sid`, `jti` | session ID, unique token ID |
| `score`, `model_id` | similarity score and the model that computed it |
| `liveness` | how liveness was checked: `head_turn` or `passive` (trusted device) |
| `device_key`, `trust` | the proven device key (or `null`) and its trust level for this person |
| `iat`, `exp` | issued at, expires 60 s later |
| `ticket` | only for a session opened with a [ticket](tickets.md): the ticket's `jti` |

## Checks

1. Split the three parts and check the `face1` prefix.
2. Verify the signature with the key from `GET /v1/keys` whose `kid` matches.
3. Check `exp`, `aud`, `site` and `device`.
4. Accept each `jti` only once (keep it until its `exp`).
5. With [tickets](tickets.md), check that `ticket` is the `jti` you issued for this login attempt.
6. Only then open the session of `sub`. For a sensitive action, require `liveness === "head_turn"`.

## Example in Node.js

No dependency: `node:crypto` supports Ed25519 (Node.js 16 and later).

```js
import { createPublicKey, verify } from "node:crypto"

/** Returns the assertion's claims if it is valid and fresh, otherwise null. */
export function verifyAssertion(assertion, publicKey, { site, device, ticket, seen }) {
  const [prefix, payload, signature, extra] = assertion.split(".")
  if (prefix !== "face1" || !payload || !signature || extra !== undefined) return null

  // publicKey: `public_key` from GET /v1/keys (raw Ed25519 key, base64url).
  const key = createPublicKey({ key: { kty: "OKP", crv: "Ed25519", x: publicKey }, format: "jwk" })
  const signed = Buffer.from(`${prefix}.${payload}`)
  if (!verify(null, signed, key, Buffer.from(signature, "base64url"))) return null

  const claims = JSON.parse(Buffer.from(payload, "base64url").toString("utf8"))
  const now = Math.floor(Date.now() / 1000)
  if (claims.exp <= now || claims.aud !== "kiosk") return null
  if (claims.site !== site || claims.device !== device) return null
  // ticket: the jti of the ticket issued for this login attempt, if any.
  if (ticket !== undefined && claims.ticket !== ticket) return null
  if (seen.has(claims.jti)) return null // a replay; keep each jti until its exp
  seen.add(claims.jti)
  return claims
}
```

`seen` stands for your replay store (a database table or a cache with expiry, shared between instances). The service's own verification, used by its tests, is `assertion::verify` in [src/assertion.rs](../src/assertion.rs).
