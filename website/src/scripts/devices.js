// A laptop and a phone drawn in code, with an app capture as their screen. Generic on purpose: no maker's logo, no
// shape that belongs to one brand. Units are centimetres.
//
// A screen is given as { frame, pane, layout }: the capture of the app's window, its minutes pane unrolled to its full
// height, and where that pane sits in the window, written by scripts/screens.mjs. The phone's screen is the pane alone.
import {
  AdditiveBlending,
  CanvasTexture,
  CircleGeometry,
  CylinderGeometry,
  ExtrudeGeometry,
  Group,
  MathUtils,
  Mesh,
  MeshBasicMaterial,
  MeshPhysicalMaterial,
  MeshStandardMaterial,
  PlaneGeometry,
  Quaternion,
  SRGBColorSpace,
  Shape,
  ShapeGeometry,
  Vector2,
  Vector3,
  Vector4,
} from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";
import { mergeGeometries } from "three/addons/utils/BufferGeometryUtils.js";

// Graphite on a light page, silver on a dark one: the device always stands out from what is behind it.
const FINISH = {
  light: { metal: 0x606064, keys: 0x101012, well: 0x08080a, legend: "#c9c9ce", ground: 1, spill: 0.07, sheen: 0.1 },
  dark: { metal: 0x9fa0a6, keys: 0x17171a, well: 0x0b0b0d, legend: "#d8d8dc", ground: 0, spill: 0.16, sheen: 0.28 },
};

function outline(width, height, radius) {
  const x = -width / 2;
  const y = -height / 2;
  const shape = new Shape();
  shape.moveTo(x + radius, y);
  shape.lineTo(x + width - radius, y);
  shape.absarc(x + width - radius, y + radius, radius, -Math.PI / 2, 0, false);
  shape.lineTo(x + width, y + height - radius);
  shape.absarc(x + width - radius, y + height - radius, radius, 0, Math.PI / 2, false);
  shape.lineTo(x + radius, y + height);
  shape.absarc(x + radius, y + height - radius, radius, Math.PI / 2, Math.PI, false);
  shape.lineTo(x, y + radius);
  shape.absarc(x + radius, y + radius, radius, Math.PI, Math.PI * 1.5, false);
  return shape;
}

// A rounded plate with softened edges, centred, its thickness along z.
function slab(width, height, depth, radius, bevel) {
  const core = depth - 2 * bevel;
  const geometry = new ExtrudeGeometry(outline(width - 2 * bevel, height - 2 * bevel, radius - bevel), {
    depth: core,
    bevelEnabled: true,
    bevelThickness: bevel,
    bevelSize: bevel,
    bevelSegments: 10,
    curveSegments: 32,
  });
  geometry.translate(0, 0, -core / 2);
  return geometry;
}

// A flat rounded surface in the xy plane, its texture spread over the whole of it.
function flat(width, height, radius) {
  const geometry = new ShapeGeometry(outline(width, height, radius), 32);
  const position = geometry.attributes.position;
  const uv = geometry.attributes.uv;
  for (let i = 0; i < position.count; i++) uv.setXY(i, position.getX(i) / width + 0.5, position.getY(i) / height + 0.5);
  return geometry;
}

const metal = (color, roughness = 0.34) => new MeshPhysicalMaterial({ color, metalness: 1, roughness });
const black = (color = 0x050506) => new MeshBasicMaterial({ color, toneMapped: false });

// What the glass reflects, added over the screen and its black border alike: one sheet of glass, as on a real device.
function sheen(width, height, radius, most) {
  const material = new MeshPhysicalMaterial({
    color: 0x000000,
    metalness: 0,
    roughness: 0.12,
    blending: AdditiveBlending,
    transparent: true,
    depthWrite: false,
  });
  const mesh = new Mesh(flat(width, height, radius), material);
  mesh.renderOrder = 2;
  // At 0 nothing is left between the visitor and the capture: its colours are the app's.
  const strength = (amount) => {
    material.opacity = amount * most;
    mesh.visible = amount > 0.004;
  };
  return { mesh, strength };
}

// Unlit and outside tone mapping: the capture shows with the colours the app has. Where the minutes pane is, the
// screen shows the unrolled pane instead, slid by scroll(): the minutes scroll while the rest of the window stays.
function display({ frame, pane, layout }) {
  const material = new MeshBasicMaterial({ map: frame, toneMapped: false });
  const box = layout.pane;
  const uniforms = {
    paneMap: { value: pane },
    // Left, top, right and bottom of the pane, as shares of the screen counted from its top left corner.
    paneBox: {
      value: new Vector4(
        box.x / layout.width,
        box.y / layout.height,
        (box.x + box.width) / layout.width,
        (box.y + box.height) / layout.height,
      ),
    },
    // How much of the unrolled pane shows at once, and how far down it is scrolled, as shares of its height.
    paneView: { value: new Vector2(box.height / box.full, 0) },
  };
  material.onBeforeCompile = (shader) => {
    Object.assign(shader.uniforms, uniforms);
    shader.fragmentShader = shader.fragmentShader
      .replace(
        "#include <map_pars_fragment>",
        `#include <map_pars_fragment>
        uniform sampler2D paneMap;
        uniform vec4 paneBox;
        uniform vec2 paneView;`,
      )
      // Both captures are read everywhere, then one is kept: a read inside a branch would blur the pane's edge.
      .replace(
        "#include <map_fragment>",
        `vec2 place = vec2(vMapUv.x, 1.0 - vMapUv.y);
        vec2 inPane = (place - paneBox.xy) / (paneBox.zw - paneBox.xy);
        vec4 windowColor = texture2D(map, place);
        vec4 paneColor = texture2D(paneMap, vec2(inPane.x, paneView.y + inPane.y * paneView.x));
        bool inside = all(greaterThanEqual(inPane, vec2(0.0))) && all(lessThanEqual(inPane, vec2(1.0)));
        diffuseColor *= inside ? paneColor : windowColor;`,
      );
  };
  return {
    material,
    // 0 shows the top of the minutes, 1 their end.
    scroll(amount) {
      uniforms.paneView.value.y = amount * (1 - uniforms.paneView.value.x);
    },
    // 0 is a screen that is off, 1 one that is on.
    light(amount) {
      material.color.setScalar(amount);
    },
    // The share of the screen's height the pane takes, and how many of its own heights it is long, unrolled.
    pane: { share: box.height / layout.height, length: box.full / box.height },
  };
}

function drawing(width, height, paint) {
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(width);
  canvas.height = Math.round(height);
  paint(canvas.getContext("2d"), canvas);
  const texture = new CanvasTexture(canvas);
  texture.colorSpace = SRGBColorSpace;
  texture.anisotropy = 8;
  return texture;
}

// The shadow of a rounded plate resting on the page, drawn once: a dark line where it touches, a wide pool around.
// A blurred shape rather than a shadow map: it costs nothing to draw again and never flickers.
function ground(width, depth, radius, opacity) {
  const room = 16;
  const scale = 9;
  const full = [(width + 2 * room) * scale, (depth + 2 * room) * scale];
  const map = drawing(...full, (context, canvas) => {
    for (const [blur, alpha, grow, drop] of [
      [13, 0.2, 1, 2.2],
      [5, 0.26, 0.4, 0.9],
      [1.1, 0.6, -0.25, 0.1],
    ]) {
      // The shape itself is drawn out of sight: only its blurred shadow lands on the canvas.
      context.shadowColor = `rgb(0 0 0 / ${alpha})`;
      context.shadowBlur = blur * scale;
      context.shadowOffsetX = canvas.width * 2;
      context.shadowOffsetY = drop * scale;
      context.beginPath();
      context.roundRect(
        (room - grow) * scale - canvas.width * 2,
        (room - grow) * scale,
        (width + 2 * grow) * scale,
        (depth + 2 * grow) * scale,
        (radius + grow) * scale,
      );
      context.fill();
    }
    // A grain finer than the eye sees breaks the rings a slow gradient would show.
    const image = context.getImageData(0, 0, canvas.width, canvas.height);
    for (let i = 3; i < image.data.length; i += 4) if (image.data[i]) image.data[i] += Math.random() * 2.4 - 1.2;
    context.putImageData(image, 0, 0);
  });
  const mesh = new Mesh(
    new PlaneGeometry(width + 2 * room, depth + 2 * room),
    new MeshBasicMaterial({ map, transparent: true, opacity, depthWrite: false, toneMapped: false }),
  );
  mesh.rotation.x = -Math.PI / 2;
  mesh.renderOrder = -1;
  mesh.visible = opacity > 0;
  return mesh;
}

const aspect = ({ width, height }) => width / height;

// A French keyboard, row by row: what each key says and how wide it is, in keys. The first row is half as high.
const ROWS = [
  ["esc:1.5", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "suppr"],
  ["²", "&", "é", '"', "'", "(", "-", "è", "_", "ç", "à", ")", "=", "⌫:1.5"],
  ["⇥:1.5", ..."AZERTYUIOP", "^", "$", "↵"],
  ["⇪:1.75", ..."QSDFGHJKLM", "ù", "*", ":0.75"],
  ["⇧:1.25", "<", ..."WXCVBN", ",", ";", "colon", "!", "⇧:2.25"],
  ["fn", "ctrl", "⊞", "alt:1.25", ":5", "alt gr:1.25", "ctrl", "←", "↑↓", "→"],
];

function keyboard(finish) {
  const unit = 1.82;
  const gap = 0.2;
  const width = 14.5 * unit;
  const heights = [0.98, ...Array(5).fill(1.78)];
  const depth = heights.reduce((sum, height) => sum + height, 0);
  const keys = [];
  const words = [];
  const add = (x, z, w, d, word) => {
    const box = new RoundedBoxGeometry(w - gap, 0.16, d - gap, 3, 0.07);
    keys.push(box.translate(x + w / 2 - width / 2, 0, z + d / 2 - depth / 2));
    words.push({ x: x + w / 2, y: z + d / 2, word });
  };
  let z = 0;
  ROWS.forEach((row, index) => {
    let x = 0;
    for (const key of row) {
      const [, word, size = "1"] = key.match(/^(.*?)(?::([\d.]+))?$/);
      const w = size * unit;
      if (word === "↑↓") {
        add(x, z, w, heights[index] / 2, "↑");
        add(x, z + heights[index] / 2, w, heights[index] / 2, "↓");
      } else add(x, z, w, heights[index], word === "colon" ? ":" : word);
      x += w;
    }
    z += heights[index];
  });

  const group = new Group();
  group.add(
    new Mesh(mergeGeometries(keys), new MeshStandardMaterial({ color: finish.keys, roughness: 0.58, metalness: 0.05 })),
  );
  const scale = 72;
  const map = drawing(width * scale, depth * scale, (context) => {
    context.fillStyle = finish.legend;
    context.textAlign = "center";
    context.textBaseline = "middle";
    for (const { x, y, word } of words) {
      context.font = `500 ${word.length > 1 ? 25 : 40}px system-ui, sans-serif`;
      context.fillText(word, x * scale, y * scale);
    }
  });
  const legends = new Mesh(
    new PlaneGeometry(width, depth),
    new MeshBasicMaterial({ map, transparent: true, opacity: 0.8, depthWrite: false, toneMapped: false }),
  );
  legends.rotation.x = -Math.PI / 2;
  legends.position.y = 0.095;
  legends.renderOrder = 1;
  group.add(legends);
  return { group, width, depth };
}

// The holes of a loudspeaker, as a texture: far too many to be shapes.
function speaker(width, depth) {
  const scale = 46;
  const step = 0.3 * scale;
  const map = drawing(width * scale, depth * scale, (context, canvas) => {
    context.fillStyle = "#000";
    for (let y = step / 2; y < canvas.height; y += step)
      for (let x = step / 2; x < canvas.width; x += step) {
        context.beginPath();
        context.arc(x, y, step * 0.26, 0, Math.PI * 2);
        context.fill();
      }
  });
  const mesh = new Mesh(
    new PlaneGeometry(width, depth),
    new MeshBasicMaterial({ map, transparent: true, opacity: 0.55, depthWrite: false, toneMapped: false }),
  );
  mesh.rotation.x = -Math.PI / 2;
  return mesh;
}

export function laptop(capture, theme) {
  const finish = FINISH[theme];
  const width = 31;
  const depth = 21.6;
  const thickness = 1.06;
  const lift = 0.16;
  const root = new Group();
  const shell = metal(finish.metal);

  const base = new Mesh(slab(width, depth, thickness, 1.3, 0.3), shell);
  base.rotation.x = -Math.PI / 2;
  base.position.y = lift + thickness / 2;
  root.add(base);
  const top = lift + thickness;

  // Laid on the deck, each a little higher than the last: never two surfaces close enough to fight for the same pixel.
  const lay = (mesh, x, z, height) => {
    mesh.rotation.x = -Math.PI / 2;
    mesh.position.set(x, top + height, z);
    root.add(mesh);
  };
  const board = keyboard(finish);
  const boardZ = -depth / 2 + 1.55 + board.depth / 2;
  const well = new MeshStandardMaterial({ color: finish.well, roughness: 0.95 });
  lay(new Mesh(flat(board.width + 0.3, board.depth + 0.3, 0.32), well), 0, boardZ, 0.02);
  board.group.position.set(0, top + 0.09, boardZ);
  root.add(board.group);
  for (const side of [-1, 1]) lay(speaker(1.2, board.depth - 0.3), side * (board.width / 2 + 1.1), boardZ, 0.02);

  const padZ = depth / 2 - 4.35;
  const groove = new MeshStandardMaterial({ color: finish.metal, metalness: 0.9, roughness: 0.9 });
  lay(new Mesh(flat(12.92, 7.12, 0.64), groove), 0, padZ, 0.02);
  lay(new Mesh(flat(12.8, 7, 0.58), metal(finish.metal, 0.3)), 0, padZ, 0.04);

  // Two sockets on each side.
  for (const side of [-1, 1])
    for (const z of [-6.6, -4.9]) {
      const socket = new Mesh(flat(0.95, 0.3, 0.15), black());
      socket.rotation.y = (side * Math.PI) / 2;
      socket.position.set(side * (width / 2 + 0.02), lift + thickness / 2, z);
      root.add(socket);
    }

  const barrel = new Mesh(new CylinderGeometry(0.36, 0.36, width * 0.84, 32), metal(finish.well, 0.5));
  barrel.rotation.z = Math.PI / 2;
  barrel.position.set(0, top + 0.12, -depth / 2 + 0.5);
  root.add(barrel);

  // The lid turns about the hinge: flat on the keys at 0.
  const lid = new Group();
  lid.position.copy(barrel.position);
  lid.position.y = top + 0.24;
  root.add(lid);
  const screenWidth = width - 1.5;
  const screenHeight = screenWidth / aspect(capture.layout);
  const chin = 1.05;
  const brow = 0.8;
  const start = 0.22;
  const lidDepth = screenHeight + chin + brow;
  const lidThickness = 0.44;
  const lidShell = new Mesh(slab(width, lidDepth, lidThickness, 1.3, 0.18), shell);
  lidShell.rotation.x = -Math.PI / 2;
  lidShell.position.set(0, lidThickness / 2, start + lidDepth / 2);
  lid.add(lidShell);

  // Facing the keys when closed, so facing the viewer once open; its top is the edge away from the hinge.
  const face = new Group();
  face.rotation.x = Math.PI / 2;
  lid.add(face);
  const middle = start + lidDepth / 2;
  const glassSize = [width - 0.36, lidDepth - 0.36, 1.14];
  const border = new Mesh(flat(...glassSize), black());
  border.position.set(0, middle, 0.02);
  face.add(border);
  const screenRadius = 0.4;
  const shown = display(capture);
  const screen = new Mesh(flat(screenWidth, screenHeight, screenRadius), shown.material);
  screen.position.set(0, start + chin + screenHeight / 2, 0.04);
  face.add(screen);
  const lens = new Mesh(new CircleGeometry(0.13, 32), black(0x1c1c24));
  lens.position.set(0, start + lidDepth - brow / 2 - 0.06, 0.04);
  face.add(lens);
  const reflection = sheen(...glassSize, finish.sheen);
  reflection.mesh.position.set(0, middle, 0.06);
  face.add(reflection.mesh);

  // The light of the screen on the keys, brightest by the hinge.
  const spill = new Mesh(
    new PlaneGeometry(width - 3, 11),
    new MeshBasicMaterial({
      map: drawing(64, 128, (context) => {
        const down = context.createLinearGradient(0, 0, 0, 128);
        down.addColorStop(0, "rgb(255 255 255 / 0)");
        down.addColorStop(0.12, "rgb(255 255 255 / 1)");
        down.addColorStop(1, "rgb(255 255 255 / 0)");
        context.fillStyle = down;
        context.fillRect(0, 0, 64, 128);
        const across = context.createLinearGradient(0, 0, 64, 0);
        across.addColorStop(0, "#000");
        across.addColorStop(0.2, "transparent");
        across.addColorStop(0.8, "transparent");
        across.addColorStop(1, "#000");
        context.globalCompositeOperation = "destination-out";
        context.fillStyle = across;
        context.fillRect(0, 0, 64, 128);
      }),
      transparent: true,
      blending: AdditiveBlending,
      depthWrite: false,
      toneMapped: false,
    }),
  );
  spill.renderOrder = 1;
  lay(spill, 0, -depth / 2 + 6.4, 0.24);

  root.add(ground(width, depth, 1.3, finish.ground));

  const wide = MathUtils.degToRad(104);
  function open(amount) {
    lid.rotation.x = -MathUtils.lerp(MathUtils.degToRad(9), wide, amount);
    // As on a real one, the screen comes on once there is someone to look at it.
    const on = MathUtils.smoothstep(amount, 0.18, 0.5);
    shown.light(on);
    spill.material.opacity = finish.spill * on * amount;
  }
  open(1);
  root.updateMatrixWorld(true);
  // The corners that go up as the lid opens: the highest points of the device, wherever it stands.
  const tips = [-1, 1].map((side) => {
    const tip = new Group();
    tip.position.set((side * width) / 2, lidThickness, start + lidDepth);
    lid.add(tip);
    return tip;
  });

  return {
    object: root,
    // What the camera keeps in view before diving, with room around it.
    frame: { center: new Vector3(0, 9.2, -1.6), width: 35, height: 25, margin: 1.38 },
    screen: {
      center: screen.getWorldPosition(new Vector3()),
      normal: new Vector3(0, 0, 1).applyQuaternion(screen.getWorldQuaternion(new Quaternion())),
      width: screenWidth,
      height: screenHeight,
      radius: screenRadius,
    },
    pane: shown.pane,
    scroll: shown.scroll,
    open,
    tips,
    reflect: reflection.strength,
    // Seen from above at first, then straight in front of the screen.
    elevation: MathUtils.degToRad(17),
    turn(progress) {
      root.rotation.y = MathUtils.lerp(-0.58, 0, progress);
    },
  };
}

export function phone(capture, theme) {
  const finish = FINISH[theme];
  const width = 7.15;
  const height = 14.65;
  const thickness = 0.8;
  const root = new Group();
  const shell = metal(finish.metal, 0.28);

  root.add(new Mesh(slab(width, height, thickness, 1.12, 0.2), shell));
  const glassSize = [width - 0.2, height - 0.2, 1.02];
  const front = new Mesh(flat(...glassSize), black());
  front.position.z = thickness / 2 + 0.01;
  root.add(front);
  const back = new Mesh(
    flat(...glassSize),
    new MeshPhysicalMaterial({ color: finish.metal, metalness: 0.4, roughness: 0.55 }),
  );
  back.rotation.y = Math.PI;
  back.position.z = -thickness / 2 - 0.01;
  root.add(back);

  const screenHeight = Math.min((width - 0.56) / aspect(capture.layout), height - 0.56);
  const screenWidth = screenHeight * aspect(capture.layout);
  const screenRadius = 0.84;
  const shown = display(capture);
  const screen = new Mesh(flat(screenWidth, screenHeight, screenRadius), shown.material);
  screen.position.z = thickness / 2 + 0.02;
  root.add(screen);
  const lens = new Mesh(new CircleGeometry(0.16, 32), black());
  lens.position.set(0, height / 2 - 0.62, thickness / 2 + 0.03);
  root.add(lens);
  const reflection = sheen(...glassSize, finish.sheen);
  reflection.mesh.position.z = thickness / 2 + 0.04;
  root.add(reflection.mesh);

  for (const [y, length] of [
    [2.4, 1.6],
    [5, 2.6],
  ]) {
    const button = new Mesh(new RoundedBoxGeometry(0.14, length, 0.34, 3, 0.06), shell);
    button.position.set(width / 2 + 0.03, y, 0);
    root.add(button);
  }

  const camera = new Mesh(
    new RoundedBoxGeometry(2.6, 2.6, 0.22, 3, 0.1),
    new MeshPhysicalMaterial({ color: 0x060607, metalness: 0, roughness: 0.08 }),
  );
  camera.position.set(-width / 2 + 1.85, height / 2 - 1.85, -thickness / 2 - 0.1);
  root.add(camera);
  for (const [x, y] of [
    [-0.6, 0.6],
    [0.6, -0.6],
  ]) {
    const glassLens = new Mesh(new CircleGeometry(0.45, 32), black(0x0a0a0c));
    glassLens.rotation.y = Math.PI;
    glassLens.position.set(camera.position.x + x, camera.position.y + y, -thickness / 2 - 0.23);
    root.add(glassLens);
  }

  const tips = [-1, 1].map((side) => {
    const tip = new Group();
    tip.position.set((side * width) / 2, height / 2, 0);
    root.add(tip);
    return tip;
  });

  const pool = ground(width - 1.4, 0.7, 0.35, finish.ground * 0.8);
  pool.position.y = -height / 2 - 1.2;
  root.add(pool);

  return {
    object: root,
    ground: pool,
    frame: { center: new Vector3(0, -0.8, 0), width: 9.5, height: 18.5, margin: 1.12 },
    screen: {
      center: new Vector3(0, 0, thickness / 2),
      normal: new Vector3(0, 0, 1),
      width: screenWidth,
      height: screenHeight,
      radius: screenRadius,
    },
    pane: shown.pane,
    scroll: shown.scroll,
    light: shown.light,
    // Raised from the table: it leans back at first, then stands.
    open(amount) {
      root.rotation.x = MathUtils.lerp(-0.75, 0, amount);
      shown.light(MathUtils.smoothstep(amount, 0.1, 0.5));
    },
    tips,
    reflect: reflection.strength,
    elevation: MathUtils.degToRad(4),
    turn(progress) {
      root.rotation.y = MathUtils.lerp(-0.86, 0, progress);
    },
  };
}
