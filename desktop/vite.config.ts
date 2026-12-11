import { defineConfig } from "vitest/config";

// The port is fixed: tauri.conf.json (devUrl) points at it.
export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: "127.0.0.1" },
  // Two pages: the main window, and the small window of a recording (src-tauri/tauri.conf.json).
  build: {
    target: "es2022",
    outDir: "dist",
    emptyOutDir: true,
    rolldownOptions: { input: { main: "index.html", floating: "floating.html" } },
  },
  test: { environment: "node", include: ["src/**/*.test.ts"] },
});
