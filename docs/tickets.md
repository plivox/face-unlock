# Session tickets

A ticket lets your application server allow **one** `/v1/live` session, without giving the browser any secret. Your server signs what the session may do; the browser only carries the ticket; face-rs checks it and accepts it once.

- [Why](#why)
- [Turning tickets on](#turning-tickets-on)
- [The flow](#the-flow)
- [Ticket format](#ticket-format)
- [Signing a ticket in Node.js](#signing-a-ticket-in-nodejs)
- [Asking face-rs for a ticket instead](#asking-face-rs-for-a-ticket-instead)
- [Checking the assertion against the ticket](#checking-the-assertion-against-the-ticket)
- [Errors](#errors)
- [Limits](#limits)

## Why

Without tickets, `/v1/live` only knows two shared secrets, and both end up in the browser:

- to **enrol**, the `hello` carries the admin token (`FACE_UNLOCK_ADMIN_TOKEN`), which also opens the whole admin API. And the person's identifier and name come from the page: whoever holds the token can enrol their own face under someone else's identifier;
- to **identify**, the `hello` carries the device token (`FACE_UNLOCK_DEVICE_TOKEN`), the same for every page, so it is public in practice. Without it, any client can open a session.

face-rs therefore cannot know that your application allowed a session, nor for whom. With tickets:

- the admin token and the shared secret stay on your servers;
- an enrolment can only be for the person your application named;
- each identification assertion carries the ticket back, so your server knows it answers its own request.

## Turning tickets on

Set a secret shared by face-rs and your application server, at least 32 bytes:

```bash
export FACE_UNLOCK_TICKET_SECRET="$(openssl rand -base64 32)"
```

| `FACE_UNLOCK_TICKET_SECRET` | `FACE_UNLOCK_DEMO` | Sessions without a ticket | `/health` → `tickets` |
|---|---|---|---|
| not set | any | as before (device token, admin token to enrol) | `off` |
| set | `1` | still allowed; a ticket, if given, is checked | `optional` |
| set | not set | refused (`ticket_required`) | `required` |

With a ticket, the device token is not needed: the ticket replaces it. The admin token in the `hello` no longer allows anything once tickets are required.

## The flow

```text
browser                 your server                       face-rs
   │── "log me in" ─────────▶│                                 │
   │                         │ signs a ticket (secret)         │
   │◀──────── ticket ────────│                                 │
   │── hello { ticket } ───────────────────────────────────────▶│ checks, uses once
   │◀────────────────────────────────── ready … result ─────────│
   │── assertion ───────────▶│                                 │
   │                         │ checks signature, exp, ticket   │
   │◀──── session opened ────│                                 │
```

1. Your server decides the session is allowed (the user asked to log in; an HR officer chose who to enrol), signs a ticket and gives it to the page.
2. The page opens `/v1/live` with `{"type": "hello", "ticket": "ft1.…"}`, plus `device`, `device_key` and `lang` as usual. It may repeat `mode`, `site`, `name` and `person_id`, but only with the ticket's values (`ticket_mismatch` otherwise).
3. For an identification, the page sends the assertion back to your server, which checks it, including the `ticket` claim.

## Ticket format

`ft1.<payload>.<mac>`, in base64url without padding. `mac` is HMAC-SHA256 of the string `ft1.<payload>`, keyed with the secret. The payload is JSON:

```json
{ "jti": "b8e0c2f4a1d3", "mode": "enroll", "site": "agence-lausanne",
  "person_id": "E-1042", "name": "Ada", "exp": 1797062520 }
```

| Field | Required | Meaning |
|---|---|---|
| `jti` | yes | Ticket ID, unique: 1 to 128 characters among `A-Z a-z 0-9 . _ -`. face-rs accepts each `jti` once. |
| `mode` | yes | `identify` or `enroll`. |
| `site` | yes | Gallery to search or to enrol into. |
| `person_id` | with `enroll` only | The person's ID in your system, 1 to 64 characters among `A-Z a-z 0-9 . _ -`. Same ID as an enrolled person: they are completed. |
| `name` | with `enroll` only | The person's first name. |
| `exp` | yes | Expiry, Unix seconds. At most 10 minutes ahead; 2 minutes is plenty. |

Unknown fields are refused. Keep the clocks of both servers in sync (NTP).

## Signing a ticket in Node.js

Without dependencies (`node:crypto`):

```js
import { createHmac, randomBytes } from "node:crypto"

const secret = process.env.FACE_UNLOCK_TICKET_SECRET

export function faceTicket({ mode, site, personId, name, ttlSeconds = 120 }) {
  const claims = {
    jti: randomBytes(16).toString("hex"),
    mode,
    site,
    ...(mode === "enroll" ? { person_id: personId, name } : {}),
    exp: Math.floor(Date.now() / 1000) + ttlSeconds,
  }
  const signed = "ft1." + Buffer.from(JSON.stringify(claims)).toString("base64url")
  const mac = createHmac("sha256", secret).update(signed).digest("base64url")
  return { ticket: `${signed}.${mac}`, jti: claims.jti }
}

// Keep the jti with the user's login attempt (e.g. in their session):
// the assertion must carry it back.
const { ticket, jti } = faceTicket({ mode: "identify", site: "agence-lausanne" })
```

## Asking face-rs for a ticket instead

A server that holds the admin token can ask face-rs to sign the ticket, rather than signing it itself:

```bash
curl -s -X POST http://127.0.0.1:8092/v1/admin/tickets \
  -H "Authorization: Bearer $FACE_UNLOCK_ADMIN_TOKEN" -H "Content-Type: application/json" \
  -d '{"mode": "enroll", "site": "agence-lausanne", "person_id": "E-1042", "name": "Ada"}'
```

```json
{ "ticket": "ft1.eyJqdGkiOi….Zk3q…", "jti": "9c4e1f0b7a2d6e8f3b5c1a9d0e7f2b4c", "exp": 1797062520 }
```

`ttl_s` (seconds, default 120, at most 600) sets the lifetime. The call answers `201`, `400 invalid_ticket_request` (+ `field`) or `409 tickets_not_enabled`. Never make this call from the browser: it needs the admin token.

## Checking the assertion against the ticket

After an identification with a ticket, the assertion has one more claim, `ticket`, equal to the ticket's `jti`:

```json
{ "sub": "E-1042", "site": "agence-lausanne", "ticket": "9c4e1f0b7a2d6e8f3b5c1a9d0e7f2b4c", "…": "…" }
```

On top of the usual checks ([Verifying assertions](assertions.md)), your server checks that `ticket` is the `jti` it issued for **this** login attempt. An assertion obtained elsewhere, even a valid one for the same person, is then refused.

The result of an enrolment is not signed: to confirm it, read `GET /v1/admin/people?site=…` from your server.

## Errors

Before `ready`, face-rs answers `{ "type": "error", "detail": "<code>" }` and closes:

| `detail` | Cause |
|---|---|
| `ticket_required` | Tickets are required and the `hello` has none. |
| `invalid_ticket` | Not a ticket, a wrong signature (another secret, a changed ticket), a wrong field, or `exp` more than 10 minutes ahead. |
| `ticket_expired` | `exp` is past. |
| `ticket_already_used` | This `jti` was already used. |
| `ticket_mismatch` | The `hello` gives a `mode`, `site`, `name` or `person_id` other than the ticket's. The ticket is used anyway. |
| `tickets_not_enabled` | A ticket was given but `FACE_UNLOCK_TICKET_SECRET` is not set. |

Each refusal is counted in `/metrics` (`face_security_events_total{kind="ticket_…"}`) and logged on `face::security`.

## Limits

- **Used tickets are kept in memory.** After a restart, a ticket that has not expired yet could be used a second time. Short lifetimes (2 minutes) keep that window small.
- **One secret for all applications.** Whoever holds it can allow any session on any site. Keep it with the other server secrets, never in a page.
- **One replica.** Each face-rs instance remembers its own used tickets: behind a load balancer, keep a session's connection on one instance, and know that a ticket could be used once per instance.
