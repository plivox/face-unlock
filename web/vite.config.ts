import { resolve } from "node:path"
import tailwindcss from "@tailwindcss/vite"
import react from "@vitejs/plugin-react"
import { defineConfig } from "vite"

// The Rust service serves the built application under /demo/ (FACE_UNLOCK_DEMO=1).
// In development, `bun run dev` proxies the API to the service (FACE_UNLOCK_URL).
const target = process.env.FACE_UNLOCK_URL ?? "http://127.0.0.1:8092"

export default defineConfig({
  base: "/demo/",
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      "@": resolve(import.meta.dirname, "./src"),
    },
  },
  server: {
    proxy: {
      "/health": target,
      "/metrics": target,
      "/v1/live": { target, ws: true },
      "/v1": target,
    },
  },
})
