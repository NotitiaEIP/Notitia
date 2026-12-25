// What every 3D scene of the site shares: its light, the captures it shows and the pace it can hold.
import {
  BackSide,
  Color,
  DoubleSide,
  ImageBitmapLoader,
  Mesh,
  MeshBasicMaterial,
  PMREMGenerator,
  PlaneGeometry,
  SRGBColorSpace,
  Scene,
  SphereGeometry,
  Texture,
  Vector3,
} from "three";

// Where each lamp hangs: its direction from the device in degrees, its size, its strength. Nothing bright faces the
// visitor, or the black glass around a screen would turn white the moment the device looks straight at them.
const LAMPS = [
  { around: 0, above: 78, width: 9, height: 5, light: 7 },
  { around: -72, above: 18, width: 1.6, height: 9, light: 7 },
  { around: 84, above: 24, width: 3.2, height: 7, light: 3.4 },
  { around: 168, above: 27, width: 13, height: 3.4, light: 3.2 },
];

// The light of a photo studio, made in code: soft lamps in a grey room, with no image to download.
export function studio(renderer, theme) {
  const dark = theme === "dark";
  const room = new Scene();
  const add = (geometry, light, side) => {
    const mesh = new Mesh(geometry, new MeshBasicMaterial({ color: new Color(light, light, light), side }));
    room.add(mesh);
    return mesh;
  };
  add(new SphereGeometry(30, 32, 16), dark ? 0.1 : 0.34, BackSide);
  // A white page sends light back up under the device; a black one does not.
  const floor = add(new PlaneGeometry(40, 40), dark ? 0.04 : 0.75, DoubleSide);
  floor.rotation.x = -Math.PI / 2;
  floor.position.y = -6;
  for (const { around, above, width, height, light } of LAMPS) {
    const lamp = add(new PlaneGeometry(width, height), light, DoubleSide);
    lamp.position.setFromSphericalCoords(10, ((90 - above) * Math.PI) / 180, (around * Math.PI) / 180);
    lamp.lookAt(new Vector3());
  }
  const generator = new PMREMGenerator(renderer);
  const { texture } = generator.fromScene(room, 0.025);
  generator.dispose();
  room.traverse((child) => {
    child.geometry?.dispose();
    child.material?.dispose();
  });
  return texture;
}

// A capture of the app, decoded away from the page's own thread, so the scroll never waits for it. Its first line is
// at the top: v runs down, unlike three's other textures.
export async function capture(renderer, url) {
  const texture = new Texture(await new ImageBitmapLoader().setOptions({ premultiplyAlpha: "none" }).loadAsync(url));
  texture.flipY = false;
  texture.colorSpace = SRGBColorSpace;
  texture.anisotropy = renderer.capabilities.getMaxAnisotropy();
  texture.needsUpdate = true;
  renderer.initTexture(texture);
  return texture;
}

// Sharp when still, as sharp as the machine can hold when moving: a slow one draws fewer pixels rather than fewer
// images. `resize` is called with the pixel ratio to draw at.
export function pace(resize) {
  const best = () => Math.min(devicePixelRatio, 2);
  let share = 1;
  let usual = 0;
  let current = 0;
  const use = (ratio) => {
    if (Math.abs(ratio - current) < 0.01) return;
    current = ratio;
    resize(ratio);
  };
  return {
    get ratio() {
      return current || (current = best());
    },
    // Called at each image of a movement, with the seconds since the one before.
    moving(elapsed) {
      usual = usual ? usual * 0.88 + elapsed * 0.12 : elapsed;
      if (usual > 0.024 && best() * share > 0.8) {
        share *= 0.8;
        usual = 0;
      }
      use(best() * share);
    },
    still() {
      usual = 0;
      use(best());
    },
  };
}
