import { svelte } from "@sveltejs/vite-plugin-svelte";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [svelte(), tailwindcss()],
  build: {
    // The server allows nothing inline (see crates/server/src/web.rs).
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
  },
  // `npm run dev` beside a running `cargo run -p server`.
  server: { proxy: { "/api": process.env.SOOTH_URL ?? "http://127.0.0.1:8420" } },
  test: { include: ["src/**/*.test.ts"] },
});
