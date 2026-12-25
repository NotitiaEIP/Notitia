// One take around a table: the voices run to the phone lying on it, the phone rises to face the visitor and shows the
// minutes as the chapters pass, then lies down again. Every image is a function of the scroll and of the pointer.
import {
  Color,
  MathUtils,
  Mesh,
  NeutralToneMapping,
  PerspectiveCamera,
  PlaneGeometry,
  Quaternion,
  Raycaster,
  SRGBColorSpace,
  Scene,
  ShaderMaterial,
  Vector2,
  Vector3,
  Vector4,
  Euler,
  Plane,
  WebGLRenderer,
} from "three";
import { phone } from "../scripts/devices.js";
import { capture, pace, studio } from "../scripts/studio.js";

const PHONE = 14.65;
const FOV = 26;
const narrow = matchMedia("(max-width: 799px)");

// lie: flat on the table (1) or facing the visitor (0). share: the phone's height in the window, once upright.
// x, y: where its centre sits in the window. read: how far down the minutes are. rings: how much of the voices shows.
const WIDE = [
  { lie: 1, yaw: 0.5, elevation: 0.78, share: 0.8, x: 0.745, y: 0.52, read: 0, rings: 1, run: 0 },
  { lie: 0, yaw: -0.42, elevation: 0.1, share: 0.8, x: 0.72, y: 0.53, read: 0, rings: 0, run: 9 },
  { lie: 0, yaw: -0.12, elevation: 0.05, share: 0.8, x: 0.72, y: 0.53, read: 0.34, rings: 0, run: 9 },
  { lie: 0, yaw: 0.2, elevation: 0.05, share: 0.8, x: 0.72, y: 0.53, read: 0.86, rings: 0, run: 9 },
  { lie: 1, yaw: -0.35, elevation: 1.05, share: 0.62, x: 0.7, y: 0.52, read: 1, rings: 1, run: 18 },
];
const NARROW = WIDE.map((pose, index) => ({
  ...pose,
  x: 0.5,
  y: [0.8, 0.4, 0.4, 0.4, 0.34][index],
  share: [0.5, 0.62, 0.62, 0.62, 0.36][index],
}));

const RINGS = {
  vertexShader: `
    varying vec2 place;
    void main() {
      place = position.xy;
      gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
    }`,
  fragmentShader: `
    varying vec2 place;
    uniform vec3 ink;
    uniform float run, strength, reach;
    uniform vec2 pointer;
    uniform float near, ratio;
    uniform vec4 words[2];

    float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
    float noise(vec2 p) {
      vec2 i = floor(p), f = fract(p);
      f = f * f * (3.0 - 2.0 * f);
      return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y);
    }
    float away(vec2 p, vec2 size, float corner) {
      vec2 d = abs(p) - size + corner;
      return length(max(d, 0.0)) + min(max(d.x, d.y), 0.0) - corner;
    }
    // Someone speaks from there: the lines shake towards them, as on a sound track.
    float voice(vec2 way, vec2 from) { return pow(max(dot(way, normalize(from)), 0.0), 14.0); }

    void main() {
      float d = away(place, vec2(3.6, 7.35), 1.05);
      vec2 way = normalize(place);
      float loud = voice(way, vec2(-1.0, 0.55)) + 0.8 * voice(way, vec2(0.9, 0.9)) + 0.9 * voice(way, vec2(0.35, -1.0));
      loud += 1.1 * near * exp(-dot(place - pointer, place - pointer) / 26.0);
      float depth = d + run;
      float shake = (noise(way * 5.5 + depth * vec2(0.45, 0.3)) - 0.5) * 2.6 + (noise(way * 13.0 + depth * vec2(-0.5, 0.6) + 40.0) - 0.5);
      float line = (depth + shake * loud * smoothstep(0.4, 6.0, d)) / 1.0;
      float width = fwidth(line);
      float drawn = 1.0 - smoothstep(0.35, 1.25, abs(fract(line - 0.5) - 0.5) / width);
      float seen = smoothstep(0.25, 1.4, d) * (1.0 - smoothstep(reach * 0.45, reach, d)) * (1.0 - smoothstep(0.35, 0.8, width));
      // The lines part around what there is to read.
      for (int i = 0; i < 2; i++) {
        vec2 at = gl_FragCoord.xy / ratio;
        vec2 out_ = max(max(words[i].xy - at, at - words[i].zw), 0.0);
        seen *= smoothstep(16.0, 130.0, length(out_));
      }
      gl_FragColor = vec4(ink, drawn * seen * strength * (0.42 + 0.58 * min(loud, 1.0)));
    }`,
};

const smooth = (t) => t * t * (3 - 2 * t);

export async function table(stage) {
  const canvas = stage.querySelector("canvas");
  const view = stage.querySelector(".view");
  const chapters = [...stage.querySelectorAll("[data-pose]")];
  const panes = JSON.parse(stage.dataset.panes);
  let renderer;
  try {
    renderer = new WebGLRenderer({ canvas, antialias: true, alpha: true, powerPreference: "high-performance" });
  } catch {
    stage.classList.remove("is-3d");
    return;
  }
  renderer.outputColorSpace = SRGBColorSpace;
  renderer.toneMapping = NeutralToneMapping;
  const scene = new Scene();
  const camera = new PerspectiveCamera(FOV, 1, 1, 400);
  const uniforms = {
    ink: { value: new Color() },
    run: { value: 0 },
    strength: { value: 0 },
    reach: { value: 0 },
    pointer: { value: new Vector2(99, 99) },
    near: { value: 0 },
    ratio: { value: 1 },
    words: { value: [new Vector4(), new Vector4()] },
  };
  const rings = new Mesh(
    new PlaneGeometry(150, 150),
    new ShaderMaterial({ ...RINGS, uniforms, transparent: true, depthWrite: false, toneMapped: false }),
  );
  scene.add(rings);

  const size = (ratio) => {
    renderer.setDrawingBufferSize(view.clientWidth, view.clientHeight, ratio);
    uniforms.ratio.value = ratio;
  };
  const quality = pace(size);

  let device;
  let marks = [];
  let shown = 0;
  let wanted = 0;
  let frame = 0;
  let last = 0;
  let arrival = 0;
  let near = 0;

  async function build() {
    const dark = document.documentElement.dataset.scheme === "dark";
    const theme = dark ? "dark" : "light";
    const texture = await capture(renderer, stage.dataset[dark ? "phoneDark" : "phoneLight"]);
    scene.environment = studio(renderer, theme);
    if (device) scene.remove(device.object);
    device = phone({ frame: texture, pane: texture, layout: panes.phone }, theme);
    // Its own shadow is the one of a phone standing up.
    device.ground.visible = false;
    scene.add(device.object);
    await renderer.compileAsync(scene, camera);
    uniforms.ink.value.set(dark ? 0xfafafa : 0x0a0a0a);
  }

  function pose(at) {
    const poses = narrow.matches ? NARROW : WIDE;
    const index = MathUtils.clamp(Math.floor(at), 0, poses.length - 2);
    const t = smooth(MathUtils.clamp(at - index, 0, 1));
    return Object.fromEntries(Object.keys(poses[0]).map((key) => [key, MathUtils.lerp(poses[index][key], poses[index + 1][key], t)]));
  }

  const flat = new Quaternion();
  const upright = new Quaternion();
  function draw() {
    if (!device) return;
    const { clientWidth: width, clientHeight: height } = view;
    const now = pose(shown);
    const came = 1 - (1 - arrival) ** 3;
    flat.setFromEuler(new Euler(-Math.PI / 2, 0, now.yaw, "XYZ"));
    upright.setFromEuler(new Euler(0, now.yaw, 0));
    device.object.quaternion.copy(upright).slerp(flat, now.lie);
    device.object.position.set(0, MathUtils.lerp(PHONE / 2 + 1, 0.42, now.lie), 0);
    device.scroll(now.read);
    // Off on the table, it lights up as it is raised.
    const on = smooth(MathUtils.clamp((0.75 - now.lie) / 0.5, 0, 1));
    device.light(on);
    device.reflect(MathUtils.lerp(1, 0.5, on));

    rings.quaternion.copy(flat);
    uniforms.run.value = now.run + 7 * came;
    uniforms.reach.value = MathUtils.lerp(9, narrow.matches ? 26 : 44, came);
    uniforms.strength.value = now.rings ** 2 * came;
    rings.visible = uniforms.strength.value > 0.01;
    uniforms.near.value = near;
    const box = view.getBoundingClientRect();
    [Math.floor(shown), Math.ceil(shown)].forEach((index, i) => {
      const words = chapters[index].querySelector(".words").getBoundingClientRect();
      uniforms.words.value[i].set(words.left - box.left, box.bottom - words.bottom, words.right - box.left, box.bottom - words.top);
    });

    const reach = height / (2 * Math.tan(MathUtils.degToRad(FOV / 2)) * ((now.share * height) / PHONE));
    const target = device.object.position;
    camera.aspect = width / height;
    camera.position.set(0, target.y + Math.sin(now.elevation) * reach, Math.cos(now.elevation) * reach);
    camera.lookAt(target);
    camera.setViewOffset(width, height, width * (0.5 - now.x), height * (0.5 - now.y), width, height);
    camera.updateProjectionMatrix();
    renderer.render(scene, camera);
  }

  function measure() {
    size(quality.ratio);
    marks = chapters.map((chapter) => {
      const box = chapter.getBoundingClientRect();
      return box.top + scrollY + box.height / 2 - innerHeight / 2;
    });
    marks[0] = 0;
    wanted = at();
    draw();
  }

  function at() {
    let index = 0;
    while (index < marks.length - 2 && scrollY > marks[index + 1]) index++;
    return index + MathUtils.clamp((scrollY - marks[index]) / (marks[index + 1] - marks[index]), 0, 1);
  }

  let hovering = false;
  function tick(time) {
    const elapsed = MathUtils.clamp((time - last) / 1000, 0, 0.1);
    last = time;
    shown += (wanted - shown) * (1 - Math.exp(-elapsed * 8));
    if (Math.abs(wanted - shown) < 0.0005) shown = wanted;
    arrival = Math.min(1, arrival + elapsed / 1.6);
    near += ((hovering ? 1 : 0) - near) * (1 - Math.exp(-elapsed * 6));
    if (Math.abs((hovering ? 1 : 0) - near) < 0.01) near = hovering ? 1 : 0;
    const still = shown === wanted && arrival === 1 && near === (hovering ? 1 : 0);
    if (still) quality.still();
    else if (elapsed) quality.moving(elapsed);
    draw();
    frame = still ? 0 : requestAnimationFrame(tick);
  }
  function wake() {
    if (frame) return;
    last = performance.now();
    frame = requestAnimationFrame(tick);
  }

  const ray = new Raycaster();
  const ground = new Plane(new Vector3(0, 1, 0), 0);
  const hit = new Vector3();
  function point(event) {
    if (event.pointerType !== "mouse") return;
    const box = canvas.getBoundingClientRect();
    ray.setFromCamera(new Vector2(((event.clientX - box.left) / box.width) * 2 - 1, 1 - ((event.clientY - box.top) / box.height) * 2), camera);
    hovering = rings.visible && Boolean(ray.ray.intersectPlane(ground, hit));
    if (hovering) {
      const place = hit.applyQuaternion(flat.clone().invert());
      uniforms.pointer.value.set(place.x, place.y);
    }
    if (rings.visible) {
      if (!frame) draw();
      wake();
    }
  }

  await build();
  measure();
  shown = wanted;
  wake();
  addEventListener("scroll", () => ((wanted = at()), wake()), { passive: true });
  addEventListener("resize", measure);
  stage.addEventListener("pointermove", point);
  stage.addEventListener("pointerleave", () => ((hovering = false), wake()));
  document.addEventListener("schemechange", async () => (await build(), draw()));
}
