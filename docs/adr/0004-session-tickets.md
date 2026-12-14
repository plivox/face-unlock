# ADR 0004: Session tickets signed by the application

- **Status:** Proposed
- **Date:** 14.12.2026
- **Related:** [Session tickets](../tickets.md), [Verifying assertions](../assertions.md)

## Context

Up to version 0.2.0, `/v1/live` had two ways to allow a session, and both put a secret in the browser:

- enrolling outside demo needed the admin token in the `hello`. That token also opens the whole admin API, so every person who enrols someone can read it in the developer tools. The person's identifier and name came from the page too: the token holder could enrol their own face under someone else's identifier, and then be identified as that person;
- identifying needed, at most, one device token shared by every page, so public in practice. Without it, anyone could open a session.

The service had no way to know that the application allowed a given session, or for whom. And an assertion did not say which request it answered: a valid assertion obtained elsewhere could be replayed to the application during its 60 seconds.

## Decision

1. **The application signs one ticket per session** with a secret it shares with the service (`FACE_UNLOCK_TICKET_SECRET`, at least 32 bytes): HMAC-SHA256 over `ft1.<payload>`, where the payload holds `jti`, `mode`, `site`, `exp` and, to enrol, `person_id` and `name`. The browser carries it and cannot make or change one.
2. **The service accepts each ticket once.** It checks the signature, the fields and `exp` (at most 10 minutes ahead), then remembers the `jti` until it expires. Mode, site and person come from the ticket; the `hello` may repeat them, not change them.
3. **Required outside demo once the secret is set.** No separate switch: setting the secret is the decision. In demo mode tickets stay optional, so the demo app keeps working.
4. **The assertion carries the ticket back** (`ticket` claim, the `jti`), so the application checks that it answers its own request.
5. **The service can also issue tickets** (`POST /v1/admin/tickets`, admin token), for a server that would rather not implement HMAC. It never belongs in a browser.

HMAC rather than a signature: both sides are servers of the same organisation, the secret never leaves them, and every language has HMAC-SHA256 in its standard library. A public-key scheme would only matter if face-rs had to be prevented from making tickets, and it is the one checking them.

## Consequences

- The admin token and the shared secret no longer reach any browser, and an enrolment is bound to the person the application named.
- The application needs a small change: sign a ticket before each session, keep its `jti` with the login attempt, compare it with the assertion's `ticket`.
- Used tickets live in memory, per instance: after a restart, or on another replica, a ticket still valid could be used again. Short lifetimes (2 minutes) keep that window small; a shared store (Redis, the database) would close it.
- The enrolment result is still not signed: the application confirms it with the admin API.
- **Breaking:** once the secret is set outside demo, clients sending only `device_token` or `admin_token` are refused (`ticket_required`).
