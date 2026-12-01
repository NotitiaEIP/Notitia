import { defineConfig } from "astro/config";

// The deployment gives the address: GitHub Pages serves the site under /Notitia until notitia.fr reaches the school's VPS.
export default defineConfig({
  site: process.env.SITE_ORIGIN,
  base: process.env.SITE_BASE || "/",
});
