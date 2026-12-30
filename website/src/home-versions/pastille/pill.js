// The recording pill, in 3D. It rests on "docks" (.dock) placed in the page, and slides from one to the next as the
// page scrolls. The page is complete without it: each dock holds a still picture of the pill until this has started.
import * as T from "three";

const root = document.documentElement;
const clamp = (x, a = 0, b = 1) => Math.min(b, Math.max(a, x));
const mix = (a, b, t) => a + (b - a) * t;
const ease = (t) => t * t * (3 - 2 * t);
const RATIO = 3.4; // width / height of the pill
const LIFT = 26; // degrees of the camera

const canvas = document.createElement("canvas");
canvas.className = "stage";
canvas.setAttribute("aria-hidden", "true");

let renderer;
try {
  renderer = new T.WebGLRenderer({ canvas, alpha: true, antialias: true, powerPreference: "low-power" });
} catch {
  renderer = null; // No WebGL: the still pictures stay.
}

if (renderer) Promise.all(["Schibsted", "Pastille"].map((f) => document.fonts.load(`700 40px ${f}`))).finally(start);

function start() {
  renderer.toneMapping = T.NeutralToneMapping;
  renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
  const scene = new T.Scene();
  const pmrem = new T.PMREMGenerator(renderer);
  // The room it reflects: even walls, so its face stays calm and readable, and a long lamp above that draws a fine line on the metal.
  const room = new T.Scene();
  room.add(new T.Mesh(new T.SphereGeometry(20, 32, 16), new T.MeshBasicMaterial({ color: "#8f8a96", side: T.BackSide })));
  const lamp = (x, y, z, w, h, power) => {
    const m = new T.Mesh(new T.PlaneGeometry(w, h), new T.MeshBasicMaterial({ color: "#fff" }));
    m.material.color.multiplyScalar(power);
    m.position.set(x, y, z);
    m.lookAt(0, 0, 0);
    room.add(m);
  };
  lamp(-4, 12, 3, 16, 5, 11);
  lamp(13, 2, -3, 3, 12, 5);
  scene.environment = pmrem.fromScene(room, 0.02).texture;
  const key = new T.DirectionalLight("#fff4e6", 0.9);
  key.position.set(-0.6, 1, 0.9);
  scene.add(key);
  const camera = new T.PerspectiveCamera(LIFT, 1, 10, 9000);

  // The body: a flat capsule 3.4 wide, 1 tall, with a crisp metal rim. Rounder edges make it look like modelling clay.
  const bevel = 0.028, depth = 0.13, r = 0.5 - bevel, half = RATIO / 2 - 0.5;
  const outline = new T.Shape();
  outline.absarc(half, 0, r, -Math.PI / 2, Math.PI / 2);
  outline.absarc(-half, 0, r, Math.PI / 2, Math.PI * 1.5);
  const body = new T.ExtrudeGeometry(outline, { depth, bevelEnabled: true, bevelThickness: bevel, bevelSize: bevel, bevelSegments: 5, curveSegments: 72 });
  body.translate(0, 0, -depth / 2);
  const face = new T.MeshPhysicalMaterial({ color: "#8c30d8", roughness: 0.5, clearcoat: 1, clearcoatRoughness: 0.22 });
  const rim = new T.MeshPhysicalMaterial({ color: "#9a5fd8", metalness: 1, roughness: 0.22 });
  const pill = new T.Group();
  pill.add(new T.Mesh(body, [face, rim]));

  // What is printed on it, on both sides.
  const side = () => {
    const paper = document.createElement("canvas");
    paper.width = 1360;
    paper.height = 400;
    const texture = new T.CanvasTexture(paper);
    texture.colorSpace = T.SRGBColorSpace;
    texture.anisotropy = 8;
    const mesh = new T.Mesh(new T.PlaneGeometry(RATIO, 1), new T.MeshBasicMaterial({ map: texture, transparent: true, toneMapped: false, depthWrite: false }));
    mesh.position.z = depth / 2 + bevel + 0.002;
    return { pen: paper.getContext("2d"), texture, mesh };
  };
  const front = side(), back = side();
  back.mesh.position.z *= -1;
  back.mesh.rotation.y = Math.PI;
  pill.add(front.mesh, back.mesh);
  write(back, "Notitia");
  scene.add(pill);

  // Its shadow, a blurred capsule on the surface under it.
  const blur = document.createElement("canvas");
  blur.width = 512;
  blur.height = 256;
  const ink = blur.getContext("2d");
  ink.filter = "blur(20px)";
  ink.fillStyle = "#1a0a26";
  ink.beginPath();
  ink.roundRect(86, 78, 340, 100, 50);
  ink.fill();
  const shadow = new T.Mesh(new T.PlaneGeometry((RATIO * 512) / 340, 256 / 100), new T.MeshBasicMaterial({ map: new T.CanvasTexture(blur), transparent: true, depthWrite: false, toneMapped: false }));
  scene.add(shadow);

  function write(face, text) {
    const { pen, texture } = face;
    pen.clearRect(0, 0, 1360, 400);
    pen.fillStyle = "#fff";
    pen.textAlign = "center";
    pen.textBaseline = "middle";
    let size = text === "zéro" ? 270 : 176;
    do pen.font = `700 ${size--}px ${text === "Planning de janvier" ? "Schibsted" : "Pastille"}, sans-serif`;
    while (pen.measureText(text).width > 1100);
    pen.letterSpacing = text === "Planning de janvier" ? "-4px" : "0px";
    pen.fillText(text, 680, 208);
    texture.needsUpdate = true;
  }
  const born = performance.now();
  function recording(now) {
    const { pen, texture } = front;
    pen.clearRect(0, 0, 1360, 400);
    const s = 754 + Math.floor((now - born) / 1000);
    pen.globalAlpha = 0.72 + 0.28 * Math.cos(now / 380);
    pen.fillStyle = "#fff";
    pen.beginPath();
    pen.arc(190, 200, 40, 0, 7);
    pen.fill();
    pen.globalAlpha = 1;
    pen.textBaseline = "middle";
    pen.textAlign = "left";
    pen.font = "600 168px Schibsted, sans-serif";
    // Each figure in its own box, so the time never shivers.
    const digits = `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
    let x = 278;
    for (const c of digits) {
      const w = c === ":" ? 50 : 98;
      pen.fillText(c, x + (w - pen.measureText(c).width) / 2, 206);
      x += w;
    }
    for (let i = 0; i < 11; i++) {
      const v = Math.abs(Math.sin(now / 420 + i * 1.7) * Math.sin(now / 910 + i * 0.6));
      const h = 26 + 150 * v * Math.sin(((i + 1) / 12) * Math.PI);
      pen.beginPath();
      pen.roundRect(764 + i * 32, 200 - h / 2, 15, h, 8);
      pen.fill();
    }
    pen.beginPath();
    pen.roundRect(1156, 156, 88, 88, 20);
    pen.fill();
    texture.needsUpdate = true;
  }

  // Where the pill rests. A dock is held while the scroll is between from and to.
  let docks = [], vw = 0, vh = 0, tall = 0, still = 0;
  const faq = document.querySelector(".faq");
  const scenes = [...document.querySelectorAll("[data-scene]")].map((s) => ({ s, pin: s.querySelector(".pin"), fades: s.matches(".scene"), was: {} }));
  function measure() {
    vw = root.clientWidth;
    vh = innerHeight;
    // On a phone the address bar comes and goes: the canvas keeps the tallest size.
    tall = canvas.clientHeight;
    renderer.setSize(vw, tall, false);
    camera.aspect = vw / tall;
    camera.position.z = tall / 2 / Math.tan((LIFT * Math.PI) / 360);
    camera.updateProjectionMatrix();
    faq.style.setProperty("--tall", `${faq.offsetHeight}px`);
    // The same lengths as --fade and --still. A scene is told between the end of its entry and the start of its exit.
    const unit = scenes[0].pin.offsetHeight / 100, fade = 75 * unit;
    still = 36 * unit;
    for (const it of scenes) {
      it.top = it.s.getBoundingClientRect().top + scrollY;
      it.end = it.top + it.s.offsetHeight - it.pin.offsetHeight;
    }
    scenes.sort((a, b) => a.top - b.top);
    scenes.forEach((it, i) => {
      const next = scenes[i + 1];
      it.enter = it.fades ? it.top + still / 2 : -1;
      it.from = it.fades ? it.enter + fade : it.top;
      it.leave = next?.fades ? next.top + still / 2 : Infinity;
      it.to = Math.max(it.from, Math.min(it.end, it.leave));
      it.fade = fade;
    });
    docks = scenes.flatMap(({ s, from, to }) => [...s.querySelectorAll(".dock")].filter((el) => el.offsetParent !== null).map((el) => {
      const d = el.dataset, [a, b] = d.hold.split(" ").map(Number), run = to - from;
      return { el, from: from + run * a, to: from + run * b, rz: +(d.rz || 0), rx: +(d.rx || 0), ry: +(d.ry || 0), say: d.say || "", shade: +(d.shade || 0.3), gone: "gone" in d };
    })).sort((a, b) => a.from - b.from);
  }

  const place = (d) => {
    const b = d.el.getBoundingClientRect();
    return { x: b.left + b.width / 2, y: b.top + b.height / 2, w: b.width };
  };

  // Sections told in steps: each step lights up in turn, at the moment the pill gets there.
  const steps = [...document.querySelectorAll("[data-steps]")].map((s) => ({ s, all: [...s.querySelectorAll(".step")], sum: s.id === "zero" }));
  function walk() {
    for (const { s, all, sum } of steps) {
      const p = +s.style.getPropertyValue("--p"), at = sum ? clamp((p - 0.06) / 0.6) * all.length : 0, now = p < 0.34 ? 0 : p < 0.69 ? 1 : 2;
      all.forEach((el, i) => {
        el.style.setProperty("--on", sum ? clamp(at - i).toFixed(2) : +(i <= now));
        el.style.setProperty("--only", +(i === now));
      });
    }
  }

  const set = (it, name, value) => {
    const v = value.toFixed(4);
    if (it.was[name] !== v) it.s.style.setProperty(name, (it.was[name] = v));
  };

  let y = scrollY, then = 0;
  let mx = 0, my = 0, tx = 0, ty = 0, printed = null, last = 0, drawn = false, slow = 16;
  addEventListener("pointermove", (e) => {
    if (e.pointerType !== "mouse") return;
    mx = e.clientX / vw - 0.5;
    my = e.clientY / vh - 0.5;
  }, { passive: true });

  function frame(now) {
    requestAnimationFrame(frame);
    const dt = Math.min(100, now - then);
    then = now;
    // Everything follows the scroll with a little inertia, but never so late that a scene moves before it has gone.
    y += (scrollY - y) * (1 - Math.exp(-dt / 95));
    y = clamp(y, scrollY - still * 0.45, scrollY + still * 0.45);
    if (Math.abs(scrollY - y) < 0.3) y = scrollY;
    let shown = scenes[0];
    for (const it of scenes) {
      const enter = it.fades ? ease(clamp((y - it.enter) / it.fade)) : 1, leave = ease(clamp((y - it.leave) / it.fade));
      set(it, "--p", clamp((y - it.from) / Math.max(1, it.to - it.from)));
      // Once covered, it is no longer worth drawing.
      set(it, "--in", leave === 1 ? 0 : enter);
      set(it, "--out", leave);
      if (enter > 0.5) shown = it;
      const touch = enter > 0.5 && leave < 0.5 ? "auto" : "none";
      if (it.pin.style.pointerEvents !== touch) it.pin.style.pointerEvents = touch;
    }
    const tone = "dark" in shown.s.dataset && y < shown.end + vh - 40 ? "dark" : "light";
    if (root.dataset.tone !== tone) root.dataset.tone = tone;
    walk();
    morph();
    let i = docks.findIndex((d) => y < d.to);
    if (i < 0) i = docks.length - 1;
    let a = docks[i], b = a, t = 0;
    if (y < a.from && i > 0) {
      b = a;
      a = docks[i - 1];
      // Across a long stretch without docks, it leaves with its own section, and comes back with the next one.
      const go = Math.max(a.to, b.from - scenes[0].fade - still / 2);
      t = clamp((y - go) / Math.max(1, b.from - go));
    }
    const e = ease(t), A = place(a), B = place(b), fly = Math.sin(Math.PI * t);
    if (t > 0) A.y = Math.max(A.y, -A.w);
    tx += (mx - tx) * 0.08;
    ty += (my - ty) * 0.08;
    const x = mix(A.x, B.x, e), top = mix(A.y, B.y, e);
    const w = mix(a.gone ? A.w * 0.2 : A.w, B.w, e) * (1 + 0.08 * fly);
    const say = t < 0.5 ? a.say : b.say;
    const h = w / RATIO;
    const bob = a === b && a.el.dataset.bob ? Math.sin(now / 900) * 0.02 : 0;
    pill.visible = !(a.gone && t < 0.02);
    pill.position.set(x - vw / 2, tall / 2 - top + bob * h * 2, h * 0.3 + fly * h * 0.9);
    pill.scale.setScalar(h);
    // One full turn between two docks: what is printed changes while its back faces us.
    pill.rotation.set(mix(a.rx, b.rx, e) + ty * 0.25 + bob, mix(a.ry, b.ry, e) + e * Math.PI * 2 + tx * 0.45, mix(a.rz, b.rz, e) - fly * 0.12);
    shadow.visible = pill.visible;
    shadow.position.set(x - vw / 2 + h * (0.07 + fly * 0.5), tall / 2 - top - h * (0.13 + fly * 0.7), -h * 0.05);
    shadow.rotation.z = pill.rotation.z;
    shadow.scale.set(h * Math.max(0.16, Math.abs(Math.cos(pill.rotation.y))) * (1 + fly * 0.2), h * (1 + fly * 0.2), 1);
    shadow.material.opacity = mix(a.shade, b.shade, e) * (1 - 0.62 * fly);
    if (say === "") {
      if (now - last > 66 || printed !== "") recording(now), (last = now);
    } else if (printed !== say) write(front, say);
    printed = say;
    const seen = top > -w && top < tall + w;
    if (seen || drawn) renderer.render(scene, camera);
    drawn = seen;
    // A screen that cannot follow gets a softer pill rather than a jerky page.
    slow = slow * 0.95 + dt * 0.05;
    if (slow > 26 && now - born > 4000 && renderer.getPixelRatio() > 1) {
      renderer.setPixelRatio(1);
      measure();
    }
  }

  // On Stop, the pill opens into the real minutes: the window is first cut to the pill's own shape.
  const win = document.querySelector(".win"), stop = win.closest("[data-scene]");
  const seed = stop.querySelector(".dock");
  function morph() {
    const p = +stop.style.getPropertyValue("--p");
    const t = ease(clamp((p - 0.14) / 0.24)), W = win.offsetWidth, H = win.offsetHeight, w = seed.offsetWidth, h = w / RATIO;
    win.style.visibility = p < 0.14 ? "hidden" : "visible";
    win.style.clipPath = t < 1 ? `inset(${((H - h) / 2) * (1 - t)}px ${((W - w) / 2) * (1 - t)}px round ${mix(h / 2, 14, t)}px)` : "none";
    win.style.setProperty("--veil", clamp(1 - (t - 0.12) / 0.5).toFixed(3));
    canvas.style.visibility = p >= 0.14 && y < docks.find((d) => d.gone).to + 2 ? "hidden" : "visible";
    stop.style.setProperty("--said", clamp((p - 0.28) / 0.12).toFixed(3));
    const near = ease(clamp((p - 0.42) / 0.16)), tall = W < H;
    // Only the actions stay, as a sheet of their own.
    if (near > 0) win.style.clipPath = `inset(${(tall ? 49 : 38) * near}% 0 0 ${(tall ? 0 : 45.4) * near}% round ${tall ? 34 : 14}px)`;
    stop.style.setProperty("--near", near.toFixed(4));
    stop.style.setProperty("--m1", ease(clamp((p - 0.6) / 0.08)).toFixed(3));
    stop.style.setProperty("--m2", ease(clamp((p - 0.7) / 0.08)).toFixed(3));
    stop.style.setProperty("--m3", ease(clamp((p - 0.8) / 0.08)).toFixed(3));
  }

  document.body.append(canvas);
  root.classList.add("alive");
  measure();
  // The page has just grown: go back to the section the address asks for.
  if (location.hash) document.getElementById(location.hash.slice(1))?.scrollIntoView();
  y = scrollY;
  new ResizeObserver(measure).observe(document.body);
  addEventListener("resize", measure);
  addEventListener("load", measure);
  requestAnimationFrame(frame);
}
