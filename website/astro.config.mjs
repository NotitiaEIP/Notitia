import { defineConfig } from "astro/config";
import { betaRelay } from "./scripts/beta-relay.mjs";

// The deployment gives the address: GitHub Pages serves the site under /Notitia until notitia.fr reaches the school's VPS.
export default defineConfig({
  site: process.env.SITE_ORIGIN,
  base: process.env.SITE_BASE || "/",
  // On its own, the dev server may listen on IPv6 only, where a browser asking for 127.0.0.1 (or a VPN that cuts IPv6)
  // finds nothing.
  server: { host: "127.0.0.1", port: 4321 },
  // The 3D of the home page is one large piece on purpose: Three.js, fetched only when the stage comes into view.
  vite: { plugins: [betaRelay()], build: { chunkSizeWarningLimit: 700 } },
});
