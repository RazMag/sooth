import { svelte } from "@sveltejs/vite-plugin-svelte";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vitest/config";
import { mockServer } from "./mock/server.ts";

export default defineConfig(({ mode }) => ({
  // `npm run mock` needs no server: see mock/.
  plugins: [svelte(), tailwindcss(), mode === "mock" && mockServer(process.env.SCENARIO)],
  build: {
    // The server allows nothing inline (see crates/server/src/web.rs).
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
  },
  // `npm run dev` beside a running `cargo run -p server`.
  server: { proxy: { "/api": process.env.SOOTH_URL ?? "http://127.0.0.1:8420" } },
  test: { include: ["src/**/*.test.ts"] },
}));
