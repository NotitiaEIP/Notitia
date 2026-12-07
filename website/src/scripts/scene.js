// The stage of the home page: the device turns to face the visitor as the page scrolls, then the view dives into its
// screen and the page goes on. Scrolling back plays it backwards: everything is a function of how far the stage is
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

const smooth = (from, to, x) => {
  const t = MathUtils.clamp((x - from) / (to - from), 0, 1);
  return t * t * (3 - 2 * t);
};

export async function mount(stage, describe) {
  const sticky = stage.querySelector(".stage-sticky");
  const canvas = stage.querySelector("canvas");
  const fade = stage.querySelector(".stage-fade");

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

  async function build() {
    const kind = narrow.matches ? "phone" : "laptop";
    // Light unless the visitor chose dark with the button of the header.
    const theme = document.documentElement.dataset.scheme === "dark" ? "dark" : "light";
    const texture = await loader.loadAsync(stage.dataset[`${kind}${theme === "dark" ? "Dark" : "Light"}`]);
    texture.colorSpace = SRGBColorSpace;
    texture.anisotropy = renderer.capabilities.getMaxAnisotropy();
    if (device) {
      scene.remove(device.object);
      dispose(device.object);
    }
    device = (kind === "phone" ? phone : laptop)(texture, theme);
    scene.add(device.object);
    draw();
  }

  function place(progress) {
    const turned = smooth(0, 0.5, progress);
    const dive = smooth(0.45, 1, progress);
    device.turn(turned);

    const { frame: whole, screen } = device;
    const half = Math.tan(MathUtils.degToRad(camera.fov / 2));
    // Far enough to see all of the device, then close enough for the screen to cover the window, a little past it.
    const away = Math.max(whole.height / 2 / half, whole.width / 2 / (half * camera.aspect)) * whole.margin;
    const inside = Math.min(screen.height / 2 / half, screen.width / 2 / (half * camera.aspect)) * 0.88;

    const from = new Vector3(0, Math.sin(device.elevation), Math.cos(device.elevation));
    const direction = from.lerp(screen.normal, turned).normalize();
    const target = whole.center.clone().lerp(screen.center, dive);
    const distance = MathUtils.lerp(away, inside, dive * dive * (3 - 2 * dive));
    camera.position.copy(target).addScaledVector(direction, distance);
    camera.lookAt(target);
    // Inside the screen, the page takes over: the stage melts into the band that follows it.
    fade.style.opacity = String(smooth(0.88, 1, progress));
  }

  function draw() {
    if (!device) return;
    place(shown);
    renderer.render(scene, camera);
  }

  function resize() {
    const { clientWidth: width, clientHeight: height } = sticky;
    renderer.setSize(width, height, false);
    // The header stays over the top of the stage: the view is centred on what it leaves visible.
    const header = document.querySelector(".site-header")?.offsetHeight ?? 0;
    camera.aspect = width / (height + header);
    camera.setViewOffset(width, height + header, 0, 0, width, height);
    camera.updateProjectionMatrix();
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
