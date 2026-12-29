import { defineConfig } from "vitest/config";

// The port is fixed: tauri.conf.json (devUrl) points at it.
export default defineConfig({
  clearScreen: false,
  // Cargo builds beside the interface: watched, its tens of thousands of files use up the watches Linux allows.
  server: { port: 1420, strictPort: true, host: "127.0.0.1", watch: { ignored: ["**/target/**"] } },
  // Two pages: the main window, and the small window of a recording (src-tauri/tauri.conf.json).
  build: {
    target: "es2022",
    outDir: "dist",
    emptyOutDir: true,
    rolldownOptions: { input: { main: "index.html", floating: "floating.html" } },
  },
  test: { environment: "node", include: ["src/**/*.test.ts"] },
});
