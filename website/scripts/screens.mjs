// Takes the home page's screenshots of the desktop app, in its demo mode, through Chrome's debugging protocol.
// Start the app first: cd desktop && npx vite. Then, from website/: npm run screens
import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const APP = process.env.APP_URL ?? "http://127.0.0.1:1420/";
const CHROME = process.env.CHROME ?? (process.platform === "win32" ? "C:/Program Files/Google/Chrome/Application/chrome.exe" : "google-chrome");
const OUT = new URL("../src/assets/screens/", import.meta.url);
const PORT = 9333;

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const chrome = spawn(CHROME, ["--headless=new", `--remote-debugging-port=${PORT}`, `--user-data-dir=${mkdtempSync(join(tmpdir(), "screens-"))}`, "--hide-scrollbars", "about:blank"], { stdio: "ignore" });

let target;
for (let i = 0; i < 50 && !target; i++) {
  await sleep(300);
  try {
    target = (await (await fetch(`http://127.0.0.1:${PORT}/json`)).json()).find((page) => page.type === "page");
  } catch {
    // Chrome is not listening yet.
  }
}
if (!target) throw new Error(`Chrome did not start: set CHROME to its path`);

const socket = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((done) => socket.addEventListener("open", done, { once: true }));
let last = 0;
const replies = new Map();
const events = [];
socket.addEventListener("message", ({ data }) => {
  const message = JSON.parse(data);
  if (message.id !== undefined) replies.get(message.id)?.(message);
  else events.filter((event) => event.method === message.method).forEach((event) => event.done(message));
});
const send = (method, params = {}) =>
  new Promise((done, fail) => {
    const id = ++last;
    replies.set(id, (message) => (message.error ? fail(new Error(`${method}: ${message.error.message}`)) : done(message.result)));
    socket.send(JSON.stringify({ id, method, params }));
  });
const once = (method) => new Promise((done) => events.push({ method, done }));
const run = (expression) => send("Runtime.evaluate", { expression, awaitPromise: true });
const shoot = async (name, clip) => {
  const { data } = await send("Page.captureScreenshot", { format: "webp", quality: 82, ...(clip && { clip }) });
  writeFileSync(new URL(`${name}.webp`, OUT), Buffer.from(data, "base64"));
  console.log(`${name}.webp`);
};
const window = (width, height, deviceScaleFactor) =>
  send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor, mobile: false });

await send("Page.enable");
for (const [scheme, suffix] of [["light", "clair"], ["dark", "sombre"]]) {
  // Twice the size the page shows them at, for sharp screens.
  await window(1200, 760, 2);
  await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: scheme }] });
  const loaded = once("Page.loadEventFired");
  await send("Page.navigate", { url: APP });
  await loaded;
  await sleep(1500);
  // The banner says the meetings are made up: the caption on the page says it instead.
  await run(`document.querySelector(".banners")?.remove()`);
  await run(`document.querySelector('.meeting-list [role="option"]')?.click()`);
  await sleep(800);
  await shoot(`compte-rendu-${suffix}`);
  // The minutes pane alone, in a phone's proportions: what the phone of the home page shows until a capture of the
  // phone app replaces it.
  await window(880, 868, 3);
  await sleep(800);
  const { result } = await send("Runtime.evaluate", {
    expression: `JSON.stringify(document.querySelector(".detail-pane").getBoundingClientRect())`,
    returnByValue: true,
  });
  const pane = JSON.parse(result.value);
  await shoot(`telephone-${suffix}`, { x: pane.x, y: 0, width: pane.width, height: 868, scale: 1 });
  await window(1200, 760, 2);
  await sleep(800);
  await run(`[...document.querySelectorAll(".nav-row button")].find((button) => button.textContent.includes("Actions"))?.click()`);
  await sleep(800);
  await shoot(`actions-${suffix}`);
}

socket.close();
chrome.kill();
