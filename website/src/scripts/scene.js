// The stage of the home page: the device turns to face the visitor as the page scrolls, then the view dives into its
// screen while the minutes scroll in the app, until the screen covers the view and the page scrolls it on, as the
// next part of the page. Scrolling back plays it backwards: everything is a function of how far the stage is
// scrolled, nothing runs on its own.
import {
  MathUtils,
  NeutralToneMapping,
  PMREMGenerator,
  PerspectiveCamera,
  SRGBColorSpace,
  Scene,
  TextureLoader,
  Vector3,
  WebGLRenderer,
} from "three";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";
import { laptop, phone } from "./devices.js";

// The phone where the page is as narrow as a phone, the laptop elsewhere.
const narrow = matchMedia("(max-width: 700px)");

// Where the dive starts, and the minutes with it.
const DIVE = 0.45;

const smooth = (from, to, x) => {
  const t = MathUtils.clamp((x - from) / (to - from), 0, 1);
  return t * t * (3 - 2 * t);
};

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

  let renderer;
  try {
    renderer = new WebGLRenderer({ canvas, antialias: true, alpha: true, powerPreference: "high-performance" });
  } catch {
    return;
  }
  renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
  renderer.outputColorSpace = SRGBColorSpace;
  renderer.toneMapping = NeutralToneMapping;

  const scene = new Scene();
  // A studio made in code: the reflections of the metal and the glass, with no image to download.
  scene.environment = new PMREMGenerator(renderer).fromScene(new RoomEnvironment(), 0.04).texture;
  // Never nearer than 1 cm nor farther than 3 m: the depth stays precise enough for the screen to sit on its glass.
  const camera = new PerspectiveCamera(30, 1, 1, 300);
  const loader = new TextureLoader();

  let device;
  let textures = [];
  // What resize() measures: the view, what the screen covers at the end, and how the minutes speed up.
  let view;
  let shown = 0;
  let wanted = 0;
  let frame = 0;
  let last = 0;

  function dispose(object) {
    object.traverse((child) => {
      child.geometry?.dispose();
      for (const material of [child.material].flat().filter(Boolean)) {
        material.map?.dispose();
        material.dispose();
      }
    });
  }

  async function load(url) {
    const texture = await loader.loadAsync(url);
    texture.colorSpace = SRGBColorSpace;
    texture.anisotropy = renderer.capabilities.getMaxAnisotropy();
    return texture;
  }

  async function build() {
    const kind = narrow.matches ? "phone" : "laptop";
    // Light unless the visitor chose dark with the button of the header.
    const theme = document.documentElement.dataset.scheme === "dark" ? "dark" : "light";
    const suffix = theme === "dark" ? "Dark" : "Light";
    // The phone shows the minutes pane alone: the pane is its whole window.
    const urls =
      kind === "phone"
        ? [stage.dataset[`phone${suffix}`]]
        : [stage.dataset[`laptop${suffix}`], stage.dataset[`laptopPane${suffix}`]];
    const loaded = await Promise.all(urls.map(load));
    const [frame, pane = frame] = loaded;
    if (device) {
      scene.remove(device.object);
      dispose(device.object);
    }
    for (const texture of textures) texture.dispose();
    textures = loaded;
    device = (kind === "phone" ? phone : laptop)({ frame, pane, layout: panes[kind] }, theme);
    scene.add(device.object);
    resize();
  }

  function place(progress) {
    const turned = smooth(0, 0.5, progress);
    const dive = smooth(DIVE, 1, progress);
    const deep = dive * dive * (3 - 2 * dive);
    device.turn(turned);
    // The minutes start slowly as the view dives, and end at the speed of the page.
    device.scroll(MathUtils.clamp((progress - DIVE) / (1 - DIVE), 0, 1) ** view.speedUp);

    const { width, height, header, below } = view;
    const { frame: whole, screen } = device;
    // The device is centred in what the header leaves visible; at the end the screen is centred in the whole view,
    // under the header too, and the canvas runs on below it.
    const centre = MathUtils.lerp((height + header) / 2, height / 2, deep);
    const tall = 2 * Math.max(centre, height + below - centre);
    camera.aspect = width / tall;
    camera.setViewOffset(width, tall, 0, tall / 2 - centre, width, height + below);
    camera.updateProjectionMatrix();

    // In pixels per centimetre: all of the device with room around it, then the screen covering the view.
    const away = Math.min((height + header) / whole.height, width / whole.width) / whole.margin;
    const half = Math.tan(MathUtils.degToRad(camera.fov / 2));
    const distance = (scale) => tall / (2 * half * scale);

    const from = new Vector3(0, Math.sin(device.elevation), Math.cos(device.elevation));
    const direction = from.lerp(screen.normal, turned).normalize();
    const target = whole.center.clone().lerp(screen.center, dive);
    const reach = MathUtils.lerp(distance(away), distance(view.inside), deep);
    camera.position.copy(target).addScaledVector(direction, reach);
    camera.lookAt(target);
  }

  function draw() {
    if (!device || !view) return;
    place(shown);
    renderer.render(scene, camera);
  }

  function resize() {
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
    canvas.style.height = `${height + below}px`;
    stage.style.marginBottom = `${below}px`;
    renderer.setSize(width, height + below, false);
    // How fast the minutes speed up: at the end of the stage they move as fast as the page, which goes on with them.
    const run = stage.offsetHeight - innerHeight;
    const unrolled = pane.share * screen.height * inside * (pane.length - 1);
    const speedUp = MathUtils.clamp(((1 - DIVE) * run) / Math.max(unrolled, 1), 1, 4);
    view = { width, height, header, below, inside, speedUp };
    draw();
  }

  function progress() {
    const box = stage.getBoundingClientRect();
    const run = box.height - innerHeight;
    return run > 0 ? MathUtils.clamp(-box.top / run, 0, 1) : 0;
  }

  // The view follows the scroll with a little delay, so a jump of the wheel still reads as a movement.
  function tick(now) {
    const elapsed = Math.min((now - last) / 1000, 0.1);
    last = now;
    shown += (wanted - shown) * (1 - Math.exp(-elapsed * 9));
    if (Math.abs(wanted - shown) < 0.0005) shown = wanted;
    draw();
    frame = shown === wanted ? 0 : requestAnimationFrame(tick);
  }

  function follow() {
    wanted = progress();
    if (!frame) {
      last = performance.now();
      frame = requestAnimationFrame(tick);
    }
  }

  await build();
  stage.classList.add("is-3d");
  sticky.setAttribute("role", "img");
  sticky.setAttribute("aria-label", describe);
  shown = wanted = progress();
  resize();

  addEventListener("scroll", follow, { passive: true });
  addEventListener("resize", resize);
  document.addEventListener("schemechange", build);
  narrow.addEventListener("change", build);
}
