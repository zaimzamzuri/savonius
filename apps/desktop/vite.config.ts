import tailwind from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// The engine serves the result itself, so there is no development server: "npm run dev" builds again after every
// change, and "cargo run -p cli -- serve --pages apps/desktop/dist" shows it.
export default defineConfig({
  plugins: [react(), tailwind()],
  build: { target: "es2024", sourcemap: false, assetsInlineLimit: 0, chunkSizeWarningLimit: 900 },
  test: { environment: "node", setupFiles: ["src/testing.ts"] },
});
