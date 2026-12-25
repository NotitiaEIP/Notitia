// The stage of the home page: the laptop opens as it comes up, turns to face the visitor as the page scrolls, then the
// view dives into its screen while the minutes scroll in the app, until the screen covers the view and the page
// scrolls it on, as the next part of the page. Scrolling back plays it backwards: everything is a function of how far
// the page is scrolled and of where the pointer is, nothing runs on its own.
import {
  MathUtils,
  NeutralToneMapping,
  PerspectiveCamera,
  SRGBColorSpace,
  Scene,
  Vector2,
  Vector3,
  WebGLRenderer,
} from "three";
import { laptop, phone } from "./devices.js";
import { capture, pace, studio } from "./studio.js";

// The phone where the page is as narrow as a phone, the laptop elsewhere.
const narrow = matchMedia("(max-width: 700px)");
const mouse = matchMedia("(hover: hover) and (pointer: fine)");

// Where the dive starts, and the minutes with it.
const DIVE = 0.42;
// Shares of what is left that go by in a second, for the scroll and for the pointer.
const FOLLOW = 13;
const LEAN = 7;
// How far below the title the top of the device waits while it comes up, in pixels.
const WAIT = 12;

const { clamp, lerp, smoothstep, smootherstep } = MathUtils;

// The fewest pixels per centimetre for the round-cornered screen, centred on the view, to cover the point (x, y) from
// its centre, and so all of the view: its corners count, or the bezel would show in the corners of the window.
function cover({ width, height, radius }, x, y) {
  const covers = (scale) => {
    if (x > (width / 2) * scale || y > (height / 2) * scale) return false;
    const past = [x - (width / 2 - radius) * scale, y - (height / 2 - radius) * scale];
    return past[0] <= 0 || past[1] <= 0 || Math.hypot(...past) <= radius * scale;
  };
  let low = Math.max((2 * x) / width, (2 * y) / height);
  let high = low * 2;
  for (let i = 0; i < 40; i++) {
    const middle = (low + high) / 2;
    if (covers(middle)) high = middle;
    else low = middle;
  }
  return high;
}

export async function mount(stage, describe) {
  const panes = JSON.parse(stage.dataset.panes);
  const sticky = stage.querySelector(".stage-sticky");
  const canvas = stage.querySelector("canvas");
  const renderer = new WebGLRenderer({ canvas, antialias: true, alpha: true, powerPreference: "high-performance" });
  renderer.outputColorSpace = SRGBColorSpace;
  renderer.toneMapping = NeutralToneMapping;

  const scene = new Scene();
  const camera = new PerspectiveCamera(30, 1, 1, 300);
  const quality = pace((ratio) => {
    renderer.setDrawingBufferSize(view.width, view.height + view.below, ratio);
  });

  let device;
  let textures = [];
  // What measure() finds: the view, what the screen covers at the end, and how the minutes speed up.
  let view;
  // In pixels scrolled past the moment the stage fills the window: below 0, it is still coming up.
  let shown = 0;
  let wanted = 0;
  const lean = new Vector2();
  const leaning = new Vector2();
  let frame = 0;
  let last = 0;
  let building = 0;

  function dispose(object) {
    object.traverse((child) => {
      child.geometry?.dispose();
      for (const material of [child.material].flat().filter(Boolean)) {
        material.map?.dispose();
        material.dispose();
      }
    });
  }

  async function build() {
    const turn = ++building;
    const kind = narrow.matches ? "phone" : "laptop";
    // Light unless the visitor chose dark with the button of the header.
    const theme = document.documentElement.dataset.scheme === "dark" ? "dark" : "light";
    const suffix = theme === "dark" ? "Dark" : "Light";
    // The phone shows the minutes pane alone: the pane is its whole window.
    const urls =
      kind === "phone"
        ? [stage.dataset[`phone${suffix}`]]
        : [stage.dataset[`laptop${suffix}`], stage.dataset[`laptopPane${suffix}`]];
    const loaded = await Promise.all(urls.map((url) => capture(renderer, url)));
    const [frameMap, pane = frameMap] = loaded;
    const next = (kind === "phone" ? phone : laptop)({ frame: frameMap, pane, layout: panes[kind] }, theme);
    const light = studio(renderer, theme);
    // The shaders are ready before the device shows, or the first scroll would wait for them.
    const waiting = new Scene();
    waiting.environment = light;
    waiting.add(next.object);
    await renderer.compileAsync(waiting, camera);
    // Two clicks on the dark mode button: only the last one counts.
    if (turn !== building) {
      dispose(next.object);
      light.dispose();
      for (const texture of loaded) texture.dispose();
      return;
    }
    if (device) {
      scene.remove(device.object);
      dispose(device.object);
      scene.environment.dispose();
    }
    for (const texture of textures) texture.dispose();
    textures = loaded;
    scene.environment = light;
    device = next;
    scene.add(device.object);
    measure();
  }

  const from = new Vector3();
  const target = new Vector3();
  const tip = new Vector3();

  function place(position) {
    const { width, height, header, below, lead, run } = view;
    const entering = clamp(1 + position / lead, 0, 1);
    const progress = clamp(position / run, 0, 1);
    const turned = smoothstep((position + lead) / (lead + run * 0.46), 0, 1);
    const dive = smoothstep(progress, DIVE, 1);
    const deep = smootherstep(dive, 0, 1);

    device.open(lerp(0.5, 1, smoothstep(entering, 0, 0.94)));
    device.turn(turned);
    device.reflect(1 - smoothstep(dive, 0, 0.6));
    // The minutes start slowly as the view dives, and end at the speed of the page.
    device.scroll(clamp((progress - DIVE) / (1 - DIVE), 0, 1) ** view.speedUp);

    const { frame: whole, screen } = device;
    // The device is centred in what the header leaves visible; at the end the screen is centred in the whole view,
    // under the header too, and the canvas runs on below it.
    const centre = lerp((height + header) / 2, height / 2, deep);
    const tall = 2 * Math.max(centre, height + below - centre);
    camera.aspect = width / tall;
    const above = tall / 2 - centre;
    camera.setViewOffset(width, tall, 0, above, width, height + below);

    // In pixels per centimetre: all of the device with room around it, then the screen covering the view.
    const away = Math.min((height - header) / whole.height, width / whole.width) / whole.margin;
    const half = Math.tan(MathUtils.degToRad(camera.fov / 2));
    const distance = (scale) => tall / (2 * half * scale);
    // Seen from a little higher while it opens; the pointer moves the visitor's head, less and less as they go in.
    const steady = 1 - deep;
    const rise = device.elevation + (1 - entering) * 0.2 + lean.y * 0.05 * steady;
    const around = lean.x * 0.09 * steady;

    from.set(Math.sin(around) * Math.cos(rise), Math.sin(rise), Math.cos(around) * Math.cos(rise));
    from.lerp(screen.normal, smoothstep(turned, 0.35, 1) * smoothstep(progress, 0.2, 0.75)).normalize();
    target.copy(whole.center).lerp(screen.center, dive);
    // The scale is interpolated, not the distance: the view goes in at an even pace instead of rushing at the end.
    const scale = Math.exp(lerp(Math.log(away), Math.log(view.inside), deep));
    const reach = distance(deep === 1 ? view.inside : scale);
    camera.position.copy(target).addScaledVector(from, reach);
    camera.lookAt(target);
    // As near and as far as the device goes, no more: the depth stays precise and no surface flickers through another.
    camera.near = Math.max(2, reach - 40);
    camera.far = reach + 70;
    camera.updateProjectionMatrix();

    // While it comes up, it waits right under the title rather than at the middle of a view still out of sight.
    const early = 1 - smoothstep(entering, 0, 1);
    if (!early) return;
    scene.updateMatrixWorld();
    camera.updateMatrixWorld();
    const top = Math.min(
      ...device.tips.map((corner) => ((1 - corner.getWorldPosition(tip).project(camera).y) / 2) * (height + below)),
    );
    camera.setViewOffset(width, tall, 0, above + Math.max(0, top - WAIT) * early, width, height + below);
  }

  function draw() {
    if (!device || !view) return;
    place(shown);
    renderer.render(scene, camera);
  }

  function measure() {
    if (!device) return;
    const { clientWidth: width, clientHeight: height } = sticky;
    // The header stays over the top of the stage: the device is framed in what it leaves visible.
    const header = document.querySelector(".site-header")?.offsetHeight ?? 0;
    const { screen, pane } = device;
    // A pixel past each edge, so no edge of the screen ever shows.
    const inside = cover(screen, width / 2 + 1, height / 2 + 1);
    // On a window wider than the screen, the screen runs on below the view: the canvas goes down to it, short of its
    // round corners, and the page that follows the stage starts there.
    const below = Math.max(0, Math.floor((screen.height / 2 - screen.radius) * inside - height / 2));
    // The window grows and shrinks with the address bar of a phone; the stage does not, so it is the one measured.
    const run = Math.max(1, stage.offsetHeight - height);
    const lead = clamp(stage.getBoundingClientRect().top + scrollY, 1, height);
    // How fast the minutes speed up: at the end of the stage they move as fast as the page, which goes on with them.
    const unrolled = pane.share * screen.height * inside * (pane.length - 1);
    const speedUp = clamp(((1 - DIVE) * run) / Math.max(unrolled, 1), 1, 4);
    const resized = !view || view.width !== width || view.height !== height || view.below !== below;
    view = { width, height, header, below, inside, lead, run, speedUp };
    if (resized) {
      canvas.style.height = `${height + below}px`;
      stage.style.marginBottom = `${below}px`;
      renderer.setDrawingBufferSize(width, height + below, quality.ratio);
    }
    wanted = position();
    if (!frame) shown = wanted;
    draw();
  }

  const position = () => clamp(-stage.getBoundingClientRect().top, -view.lead, view.run);

  // The view follows the scroll with a little delay, so a jump of the wheel still reads as a movement. The delay
  // shrinks to nothing as the stage ends: the screen covers the view before the page moves on, however fast it goes.
  function follow(elapsed) {
    shown += (wanted - shown) * (1 - Math.exp(-elapsed * FOLLOW));
    const late = Math.max(0, view.run - wanted) * 0.4;
    shown = clamp(shown, wanted - late, wanted + late);
    if (Math.abs(wanted - shown) < 0.4) shown = wanted;
    lean.lerp(leaning, 1 - Math.exp(-elapsed * LEAN));
    if (lean.distanceTo(leaning) < 0.002) lean.copy(leaning);
    return shown === wanted && lean.equals(leaning);
  }

  function tick(now) {
    const elapsed = clamp((now - last) / 1000, 0, 0.1);
    last = now;
    const arrived = follow(elapsed);
    if (arrived) quality.still();
    else if (elapsed) quality.moving(elapsed);
    draw();
    frame = arrived ? 0 : requestAnimationFrame(tick);
  }

  function wake() {
    if (frame || !device) return;
    last = performance.now();
    frame = requestAnimationFrame(tick);
  }

  await build();
  sticky.setAttribute("role", "img");
  sticky.setAttribute("aria-label", describe);
  stage.classList.add("is-ready");

  addEventListener(
    "scroll",
    () => {
      const next = position();
      if (next === wanted) return;
      wanted = next;
      wake();
    },
    { passive: true },
  );
  addEventListener("resize", measure);
  document.addEventListener("schemechange", build);
  narrow.addEventListener("change", build);
  // A graphics card that slept or restarted hands back an empty canvas.
  canvas.addEventListener("webglcontextrestored", build);
  document.addEventListener("visibilitychange", () => document.hidden || draw());

  if (!mouse.matches) return;
  stage.addEventListener("pointermove", (event) => {
    leaning.set((event.clientX / view.width) * 2 - 1, (event.clientY / view.height) * 2 - 1);
    wake();
  });
  stage.addEventListener("pointerleave", () => {
    leaning.set(0, 0);
    wake();
  });
}
