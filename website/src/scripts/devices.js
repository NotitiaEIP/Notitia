// A laptop and a phone drawn in code, with an app capture as their screen. Generic on purpose: no maker's logo, no
// shape that belongs to one brand. Units are centimetres.
//
// A screen is given as { frame, pane, layout }: the capture of the app's window, its minutes pane unrolled to its full
// height, and where that pane sits in the window, written by scripts/screens.mjs. The phone's screen is the pane alone.
import {
  CanvasTexture,
  CircleGeometry,
  CylinderGeometry,
  ExtrudeGeometry,
  Group,
  InstancedMesh,
  MathUtils,
  Matrix4,
  Mesh,
  MeshBasicMaterial,
  MeshPhysicalMaterial,
  MeshStandardMaterial,
  PlaneGeometry,
  Quaternion,
  Shape,
  ShapeGeometry,
  Vector2,
  Vector3,
  Vector4,
} from "three";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";

// Graphite on a light page, silver on a dark one: the device always stands out from what is behind it.
const FINISH = {
  light: { metal: 0x4a4b52, keys: 0x141416, shadow: 0.42 },
  dark: { metal: 0xc9cace, keys: 0x1b1b1e, shadow: 0.85 },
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
    bevelSegments: 8,
    curveSegments: 24,
  });
  geometry.translate(0, 0, -core / 2);
  return geometry;
}

// A flat rounded surface in the xy plane, its texture spread over the whole of it.
function flat(width, height, radius) {
  const geometry = new ShapeGeometry(outline(width, height, radius), 24);
  const position = geometry.attributes.position;
  const uv = geometry.attributes.uv;
  for (let i = 0; i < position.count; i++) uv.setXY(i, position.getX(i) / width + 0.5, position.getY(i) / height + 0.5);
  return geometry;
}

const metal = (color, roughness = 0.3) =>
  new MeshPhysicalMaterial({ color, metalness: 1, roughness, clearcoat: 0.25, clearcoatRoughness: 0.5 });
const glass = () =>
  new MeshPhysicalMaterial({ color: 0x060607, metalness: 0, roughness: 0.05, clearcoat: 1, clearcoatRoughness: 0.03 });
// Unlit and outside tone mapping: the capture shows with the colours the app has. Where the minutes pane is, the
// screen shows the unrolled pane instead, slid by scroll(): the minutes scroll while the rest of the window stays.
function display({ frame, pane, layout }) {
  const material = new MeshBasicMaterial({ map: frame, toneMapped: false });
  const box = layout.pane;
  const uniforms = {
    paneMap: { value: pane },
    // Left, bottom, right and top of the pane, in the screen's texture coordinates, which start at the bottom left.
    paneBox: {
      value: new Vector4(
        box.x / layout.width,
        1 - (box.y + box.height) / layout.height,
        (box.x + box.width) / layout.width,
        1 - box.y / layout.height,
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
        `vec2 inPane = (vMapUv - paneBox.xy) / (paneBox.zw - paneBox.xy);
        vec4 windowColor = texture2D(map, vMapUv);
        vec4 paneColor = texture2D(paneMap, vec2(inPane.x, 1.0 - paneView.y - (1.0 - inPane.y) * paneView.x));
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
    // The share of the screen's height the pane takes, and how many of its own heights it is long, unrolled.
    pane: { share: box.height / layout.height, length: box.full / box.height },
  };
}

// A soft dark pool under the device, drawn once: lighter than a shadow map, and it never flickers.
function shadow(width, depth, opacity) {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 128;
  const context = canvas.getContext("2d");
  const gradient = context.createRadialGradient(64, 64, 0, 64, 64, 64);
  gradient.addColorStop(0, "rgba(0,0,0,1)");
  gradient.addColorStop(1, "rgba(0,0,0,0)");
  context.fillStyle = gradient;
  context.fillRect(0, 0, 128, 128);
  const pool = new Mesh(
    new PlaneGeometry(width, depth),
    new MeshBasicMaterial({ map: new CanvasTexture(canvas), transparent: true, opacity, depthWrite: false, color: 0x000000 }),
  );
  pool.rotation.x = -Math.PI / 2;
  return pool;
}

const aspect = ({ width, height }) => width / height;

export function laptop(capture, theme) {
  const finish = FINISH[theme];
  const width = 31;
  const depth = 21.6;
  const thickness = 1.3;
  const open = MathUtils.degToRad(104);
  const root = new Group();
  const shell = metal(finish.metal);

  const base = new Mesh(slab(width, depth, thickness, 1.2, 0.3), shell);
  base.rotation.x = -Math.PI / 2;
  base.position.y = thickness / 2;
  root.add(base);

  const top = thickness + 0.003;
  const deck = new Mesh(flat(width * 0.9, 10.8, 0.5), new MeshStandardMaterial({ color: finish.keys, roughness: 0.9 }));
  deck.rotation.x = -Math.PI / 2;
  deck.position.set(0, top, -2.4);
  root.add(deck);

  // Six rows of fourteen keys, the space bar taking six places in the last one.
  const pitch = 1.88;
  const rowPitch = 1.72;
  const keyMaterial = new MeshStandardMaterial({ color: finish.keys, roughness: 0.62, metalness: 0.1 });
  const keys = new InstancedMesh(new RoundedBoxGeometry(1.6, 0.22, 1.5, 2, 0.18), keyMaterial, 6 * 14);
  const place = new Matrix4();
  let count = 0;
  for (let row = 0; row < 6; row++) {
    for (let column = 0; column < 14; column++) {
      if (row === 5 && column >= 4 && column < 10) continue;
      place.makeTranslation(-6.5 * pitch + column * pitch, top + 0.11, -2.4 - 2.5 * rowPitch + row * rowPitch);
      keys.setMatrixAt(count++, place);
    }
  }
  keys.count = count;
  root.add(keys);
  const space = new Mesh(new RoundedBoxGeometry(6 * pitch - 0.28, 0.22, 1.5, 2, 0.18), keyMaterial);
  space.position.set(0, top + 0.11, -2.4 + 2.5 * rowPitch);
  root.add(space);

  const trackpad = new Mesh(flat(11.5, 7, 0.55), metal(finish.metal, 0.2));
  trackpad.rotation.x = -Math.PI / 2;
  trackpad.position.set(0, top + 0.001, 6.1);
  root.add(trackpad);

  const hinge = new Mesh(new CylinderGeometry(0.42, 0.42, width * 0.82, 24), metal(finish.keys, 0.4));
  hinge.rotation.z = Math.PI / 2;
  hinge.position.set(0, thickness + 0.05, -depth / 2 + 0.35);
  root.add(hinge);

  // The lid turns about the hinge: flat on the keys at 0, open at `open`.
  const lid = new Group();
  lid.position.copy(hinge.position);
  lid.rotation.x = -open;
  root.add(lid);
  const lidDepth = depth - 0.5;
  const lidThickness = 0.5;
  const lidShell = new Mesh(slab(width, lidDepth, lidThickness, 1.2, 0.2), shell);
  lidShell.rotation.x = -Math.PI / 2;
  lidShell.position.set(0, lidThickness / 2, lidDepth / 2);
  lid.add(lidShell);

  // Facing the keys when closed, so facing the viewer once open; its top is the edge away from the hinge.
  const face = new Group();
  face.rotation.x = Math.PI / 2;
  face.position.y = -0.002;
  lid.add(face);
  const bezel = new Mesh(flat(width - 0.5, lidDepth - 0.5, 1), glass());
  bezel.position.y = lidDepth / 2;
  face.add(bezel);
  const screenWidth = width - 2;
  const screenHeight = screenWidth / aspect(capture.layout);
  const screenRadius = 0.25;
  const shown = display(capture);
  const screen = new Mesh(flat(screenWidth, screenHeight, screenRadius), shown.material);
  screen.position.set(0, lidDepth / 2 + 0.35, 0.015);
  face.add(screen);
  const lens = new Mesh(new CircleGeometry(0.17, 24), new MeshBasicMaterial({ color: 0x222226 }));
  lens.position.set(0, lidDepth - 0.65, 0.015);
  face.add(lens);

  const pool = shadow(48, 36, finish.shadow);
  pool.position.y = 0.01;
  root.add(pool);

  root.updateMatrixWorld(true);
  return {
    object: root,
    // What the camera keeps in view before diving, with room around it.
    frame: { center: new Vector3(0, 9.5, -2.5), width: 35, height: 25, margin: 1.45 },
    screen: {
      center: screen.getWorldPosition(new Vector3()),
      normal: new Vector3(0, 0, 1).applyQuaternion(screen.getWorldQuaternion(new Quaternion())),
      width: screenWidth,
      height: screenHeight,
      radius: screenRadius,
    },
    pane: shown.pane,
    scroll: shown.scroll,
    // Seen from above at first, then straight in front of the screen.
    elevation: MathUtils.degToRad(16),
    turn(progress) {
      root.rotation.y = MathUtils.lerp(-0.62, 0, progress);
    },
  };
}

export function phone(capture, theme) {
  const finish = FINISH[theme];
  const width = 7.15;
  const height = 14.65;
  const thickness = 0.8;
  const root = new Group();

  const frame = new Mesh(slab(width, height, thickness, 1.05, 0.22), metal(finish.metal, 0.26));
  root.add(frame);
  const front = new Mesh(flat(width - 0.12, height - 0.12, 0.98), glass());
  front.position.z = thickness / 2 + 0.002;
  root.add(front);
  const back = new Mesh(
    flat(width - 0.12, height - 0.12, 0.98),
    new MeshPhysicalMaterial({ color: finish.metal, metalness: 0.4, roughness: 0.55 }),
  );
  back.rotation.y = Math.PI;
  back.position.z = -thickness / 2 - 0.001;
  root.add(back);

  const screenHeight = Math.min((width - 0.6) / aspect(capture.layout), height - 0.6);
  const screenWidth = screenHeight * aspect(capture.layout);
  const screenRadius = 0.8;
  const shown = display(capture);
  const screen = new Mesh(flat(screenWidth, screenHeight, screenRadius), shown.material);
  screen.position.z = thickness / 2 + 0.014;
  root.add(screen);
  const lens = new Mesh(new CircleGeometry(0.16, 32), new MeshBasicMaterial({ color: 0x050506 }));
  lens.position.set(0, height / 2 - 0.62, thickness / 2 + 0.02);
  root.add(lens);

  for (const [y, length] of [
    [2.4, 1.6],
    [5, 2.6],
  ]) {
    const button = new Mesh(new RoundedBoxGeometry(0.14, length, 0.34, 2, 0.06), metal(finish.metal, 0.26));
    button.position.set(width / 2 + 0.03, y, 0);
    root.add(button);
  }

  const camera = new Mesh(new RoundedBoxGeometry(2.6, 2.6, 0.22, 3, 0.5), glass());
  camera.position.set(-width / 2 + 1.85, height / 2 - 1.85, -thickness / 2 - 0.1);
  root.add(camera);
  for (const [x, y] of [
    [-0.6, 0.6],
    [0.6, -0.6],
  ]) {
    const glassLens = new Mesh(new CircleGeometry(0.45, 32), new MeshBasicMaterial({ color: 0x0a0a0c }));
    glassLens.rotation.y = Math.PI;
    glassLens.position.set(camera.position.x + x, camera.position.y + y, -thickness / 2 - 0.22);
    root.add(glassLens);
  }

  const pool = shadow(10, 3.4, finish.shadow);
  pool.position.y = -height / 2 - 1.4;
  root.add(pool);

  return {
    object: root,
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
    elevation: MathUtils.degToRad(4),
    turn(progress) {
      root.rotation.y = MathUtils.lerp(-0.78, 0, progress);
      root.rotation.x = MathUtils.lerp(0.1, 0, progress);
    },
  };
}
