# Face Unlock demo app

The demo app of the `face-rs` service: React 19, TypeScript, Vite and [shadcn/ui](https://ui.shadcn.com) on **Base UI** (`base-nova` style, Tailwind CSS 4). The Rust service serves the output of `bun run build` under `/demo/` (with `FACE_UNLOCK_DEMO=1`); nothing is loaded from the Internet. The interface is in French and English (FR / EN switch in the header, the browser's language by default); the service sends its instructions in the same language.

See also the [service README](../README.md) and the [API reference](../docs/api.md).

## Commands

Dependencies and scripts go through [bun](https://bun.sh) (`bun.lock`):

```bash
bun install --frozen-lockfile
bun run build      # web/dist, served by face-rs under /demo/
bun run dev        # http://localhost:5173/demo/ with hot reload; the API is proxied to 127.0.0.1:8092 (FACE_UNLOCK_URL to change it)
bun run lint && bun run typecheck
```

Add a component: `bunx --bun shadcn@latest add <name>`.

On a phone, the camera is only available over **HTTPS** (or on `localhost`): go through a TLS proxy or a tunnel to the service.

## Files

| File | Role |
|---|---|
| [src/App.tsx](src/App.tsx) | tabs (Démo, Surveillance, Administration), header with the site picker |
| [src/hooks/use-live-session.ts](src/hooks/use-live-session.ts) | WebSocket session: sending frames, displayed state (step, instruction, result) |
| [src/hooks/use-camera.ts](src/hooks/use-camera.ts) | front camera, kept between sessions |
| [src/components/stage.tsx](src/components/stage.tsx) | mirrored video, face landmarks, instruction, result |
| [src/components/face-ring.tsx](src/components/face-ring.tsx) | ring around the face: ticks that follow the head; during enrolment, the filled sectors; during the identification movement, only the requested quarter |
| [src/components/session-panels.tsx](src/components/session-panels.tsx) | steps (a skipped step is "not required"), result card, enrolled people and their devices, technical details |
| [src/components/liveness-picker.tsx](src/components/liveness-picker.tsx) | cards to choose the liveness proof: description and what decides |
| [src/components/admin.tsx](src/components/admin.tsx) | Administration tab: sites, enrolment (first name and ID), people and devices, models and their download |
| [src/components/admin-token.tsx](src/components/admin-token.tsx) | admin token input, shared by Administration and Monitoring |
| [src/components/monitoring.tsx](src/components/monitoring.tsx) | Monitoring tab (`/v1/stats`, admin token if configured) |
| [src/lib/api.ts](src/lib/api.ts) | API types and calls |
| [src/lib/i18n.ts](src/lib/i18n.ts) | interface language: `useT()` gives `t(fr, en)`, choice kept in the browser |
| [src/lib/device-key.ts](src/lib/device-key.ts) | the device's non-extractable WebCrypto key (device proof) |
