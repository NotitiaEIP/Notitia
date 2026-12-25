// A meeting as a landscape: one ink line per moment, one ridge per voice. The scroll flies over it and the pointer
// lifts it; at the end it lies flat and its lines are the rules the minutes are written on.
import { InstancedBufferAttribute, InstancedBufferGeometry, BufferAttribute, MathUtils, Mesh, PerspectiveCamera, Plane, Raycaster, Scene, ShaderMaterial, Vector2, Vector3, WebGLRenderer } from "three";
import { pace } from "../scripts/studio.js";

const { clamp, lerp, smoothstep, smootherstep } = MathUtils;
const ROWS = 150;
const STEPS = 620;
const GAP = 0.8;
const WIDTH = 74;
const FOV = 36;
// Where the four things worth keeping are said: across the range (the voice) and along it (the time).
const KEPT = [[-7.5, -44], [0, -56], [7.5, -68], [0, -80]];
const FLAT = 0.74;

const shader = {
  vertexShader: `
    attribute float row;
    uniform float calm, lift;
    uniform vec2 pointer;
    uniform vec2 kept[4];
    varying float down, far;
    float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
    float noise(vec2 p) {
      vec2 i = floor(p), f = fract(p);
      f = f * f * (3.0 - 2.0 * f);
      return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y);
    }
    float bell(float x, float w) { return exp(-x * x / (w * w)); }
    void main() {
      float x = position.x, z = -row * ${GAP.toFixed(2)};
      float grain = noise(vec2(x * 1.15, z * 0.55)) * 0.56 + noise(vec2(x * 2.9 + 9.0, z * 0.9)) * 0.32 + noise(vec2(x * 6.5, z * 1.7 + 5.0)) * 0.12;
      float height = 0.16 * noise(vec2(x * 0.8, z * 1.3));
      for (int i = 0; i < 3; i++) {
        float centre = float(i - 1) * 7.5;
        float loud = smoothstep(0.38, 0.86, noise(vec2(z * 0.16, float(i) * 31.0)));
        for (int k = 0; k < 4; k++) if (abs(kept[k].x - centre) < 1.0) loud = max(loud, 1.15 * bell(z - kept[k].y, 3.0));
        height += loud * bell(x - centre, 3.1) * (0.5 + 5.2 * grain * grain);
      }
      vec2 off = vec2(x, z) - pointer;
      height += lift * exp(-dot(off, off) / 14.0) * (0.5 + 2.6 * grain);
      height *= 1.0 - calm;
      // The curtain under each line hides the ones behind it; flat, it lies down to the next line.
      float drop = mix(height + 5.0, ${GAP.toFixed(2)}, calm);
      down = position.y * drop;
      vec3 at = vec3(x, mix(height, mix(-5.0, 0.0, calm), position.y), z + position.y * ${GAP.toFixed(2)} * calm);
      vec4 seen = modelViewMatrix * vec4(at, 1.0);
      far = -seen.z;
      gl_Position = projectionMatrix * seen;
    }`,
  fragmentShader: `
    uniform float ink, paper, calm, haze, weight;
    varying float down, far;
    void main() {
      float size = max(fwidth(down), 1e-5);
      float line = 1.0 - smoothstep(weight - 0.6, weight + 0.6, down / size);
      float seen = mix(1.0 - smoothstep(haze * 0.35, haze, far), 0.13, calm);
      gl_FragColor = vec4(vec3(mix(paper, ink, line * seen)), 1.0);
    }`,
};

export async function relief(stage) {
  const view = stage.querySelector(".view");
  const canvas = stage.querySelector("canvas");
  const says = [...stage.querySelectorAll(".say")].map((element) => ({ element, from: +element.dataset.from, to: +element.dataset.to }));
  const flags = [...stage.querySelectorAll(".flag")];
  const sheet = stage.querySelector(".sheet");
  const lines = [...sheet.querySelectorAll("li")];
  const renderer = new WebGLRenderer({ canvas, antialias: true, alpha: true, powerPreference: "high-performance" });
  const scene = new Scene();
  const camera = new PerspectiveCamera(FOV, 1, 0.5, 200);

  const strip = new InstancedBufferGeometry();
  const points = new Float32Array(STEPS * 2 * 3);
  const faces = [];
  for (let i = 0; i < STEPS; i++) {
    const x = (i / (STEPS - 1) - 0.5) * WIDTH;
    points.set([x, 0, 0, x, 1, 0], i * 6);
    if (i) faces.push(i * 2 - 2, i * 2 - 1, i * 2, i * 2, i * 2 - 1, i * 2 + 1);
  }
  strip.setAttribute("position", new BufferAttribute(points, 3));
  strip.setIndex(faces);
  strip.setAttribute("row", new InstancedBufferAttribute(Float32Array.from({ length: ROWS }, (_, i) => i - 6), 1));
  strip.instanceCount = ROWS;
  const uniforms = {
    calm: { value: 0 }, lift: { value: 0 }, pointer: { value: new Vector2(0, -20) }, kept: { value: KEPT.map((at) => new Vector2(...at)) },
    ink: { value: 0 }, paper: { value: 1 }, haze: { value: 46 }, weight: { value: 1.2 },
  };
  const land = new Mesh(strip, new ShaderMaterial({ ...shader, uniforms, side: 2 }));
  land.frustumCulled = false;
  scene.add(land);

  const size = (ratio) => {
    renderer.setDrawingBufferSize(view.clientWidth, view.clientHeight, ratio);
    uniforms.weight.value = 1.05 * ratio;
  };
  const quality = pace(size);
  let shown = 0, wanted = 0, frame = 0, last = 0, lifted = 0, over = false;
  let height = 1, width = 1, row = 88, top = 0;
  const at = new Vector3();

  function colours() {
    const dark = document.documentElement.dataset.scheme === "dark";
    uniforms.ink.value = dark ? 0.96 : 0.04;
    uniforms.paper.value = dark ? 0 : 1;
  }

  function draw() {
    const flat = smootherstep(shown, FLAT, 0.93);
    const flight = Math.min(shown / 0.86, 1);
    uniforms.calm.value = smoothstep(shown, FLAT, 0.9);
    uniforms.lift.value = lifted * (1 - flat);

    // Flat, one pixel row of the list is one gap between two lines, and a line falls on the top of the list.
    const half = Math.tan(MathUtils.degToRad(FOV / 2));
    const pixels = row / GAP;
    const end = Math.round(-88 / GAP) * GAP + (height / 2 - top) / pixels;
    const z = lerp(lerp(10, -72, flight), end, flat);
    camera.position.set(0, lerp(lerp(5.6, 7.6, smoothstep(flight, 0, 0.5)), height / (2 * half * pixels), flat), z);
    camera.rotation.x = -lerp(lerp(-0.07, 0.17, smoothstep(flight, 0.02, 0.32)), Math.PI / 2, flat);
    camera.updateMatrixWorld();
    renderer.render(scene, camera);

    for (const { element, from, to } of says) {
      const seen = smoothstep(shown, from, from + 0.035) * (1 - smoothstep(shown, to - 0.035, to));
      element.style.opacity = seen;
      element.style.translate = `0 ${(shown > (from + to) / 2 ? -1 : 1) * (1 - seen) * 20}px`;
      element.style.visibility = seen < 0.01 ? "hidden" : "";
    }
    const ceiling = says[2].element.offsetTop + says[2].element.offsetHeight + 20;
    KEPT.forEach(([x, depth], index) => {
      const distance = camera.position.z - depth;
      const seen = smoothstep(shown, 0.36, 0.42) * smoothstep((width < 640 ? 18 : 40) - distance, 0, width < 640 ? 3 : 9) * smoothstep(distance, 5, 9) * (1 - smoothstep(shown, FLAT - 0.03, FLAT + 0.03));
      const flag = flags[index];
      flag.style.opacity = seen;
      if (seen < 0.01) return;
      at.set(x, 4.6, depth).project(camera);
      const left = clamp(((at.x + 1) / 2) * width, flag.offsetWidth / 2 + 12, width - flag.offsetWidth / 2 - 12);
      const grown = lerp(0.7, 1, smoothstep(24 - distance, 0, 14));
      const foot = Math.max(((1 - at.y) / 2) * height, ceiling + (flag.offsetHeight + 44) * grown);
      flag.style.transform = `translate(${left}px, ${foot}px) translate(-50%, calc(-100% - 44px * ${grown})) scale(${grown})`;
    });
    sheet.style.opacity = smoothstep(shown, 0.84, 0.88);
    sheet.style.visibility = shown < 0.84 ? "hidden" : "";
    lines.forEach((line, index) => {
      const seen = smoothstep(shown, 0.87 + index * 0.02, 0.91 + index * 0.02);
      line.style.opacity = seen;
      line.style.translate = `0 ${(1 - seen) * 14}px`;
    });
  }

  function position() {
    return clamp(-stage.getBoundingClientRect().top / (stage.offsetHeight - height), 0, 1);
  }

  function measure() {
    width = view.clientWidth;
    height = view.clientHeight;
    camera.aspect = width / height;
    camera.updateProjectionMatrix();
    const list = sheet.querySelector("ol");
    row = lines[0].offsetHeight;
    top = sheet.offsetTop + list.offsetTop;
    size(quality.ratio);
    wanted = position();
    draw();
  }

  function tick(now) {
    const elapsed = clamp((now - last) / 1000, 0, 0.1);
    last = now;
    shown += (wanted - shown) * (1 - Math.exp(-elapsed * 11));
    const late = (1 - wanted) * 0.3;
    shown = clamp(shown, wanted - late, wanted + late);
    if (Math.abs(wanted - shown) < 0.0002) shown = wanted;
    lifted += (over - lifted) * (1 - Math.exp(-elapsed * 6));
    if (Math.abs(over - lifted) < 0.01) lifted = +over;
    const still = shown === wanted && lifted === +over;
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

  flags.forEach((flag, index) => (flag.style.zIndex = flags.length - index));
  colours();
  measure();
  shown = wanted;
  draw();
  stage.classList.add("is-ready");
  addEventListener("scroll", () => ((wanted = position()), wake()), { passive: true });
  addEventListener("resize", measure);
  document.addEventListener("schemechange", () => (colours(), draw()));
  if (!matchMedia("(hover: hover) and (pointer: fine)").matches) return;
  const ray = new Raycaster();
  const ground = new Plane(new Vector3(0, 1, 0), 0);
  view.addEventListener("pointermove", (event) => {
    const box = view.getBoundingClientRect();
    ray.setFromCamera(new Vector2(((event.clientX - box.left) / width) * 2 - 1, 1 - ((event.clientY - box.top) / height) * 2), camera);
    over = Boolean(ray.ray.intersectPlane(ground, at)) && at.distanceTo(camera.position) < 42;
    if (over) uniforms.pointer.value.set(at.x, at.z);
    if (!frame) draw();
    wake();
  });
  view.addEventListener("pointerleave", () => ((over = false), wake()));
}
