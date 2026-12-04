// Brings the 3D stage only where it can play: a browser with WebGL, and a visitor who has not asked for less motion.
// Elsewhere the capture of the app stays, and nothing more is downloaded.
export function start(stage) {
  if (!stage || matchMedia("(prefers-reduced-motion: reduce)").matches || !webgl()) return;
  const observer = new IntersectionObserver(
    async (entries) => {
      if (!entries.some((entry) => entry.isIntersecting)) return;
      observer.disconnect();
      const { mount } = await import("./scene.js");
      await mount(stage, stage.dataset.describe);
    },
    { rootMargin: "50% 0px" },
  );
  observer.observe(stage);
}

function webgl() {
  try {
    return Boolean(document.createElement("canvas").getContext("webgl2"));
  } catch {
    return false;
  }
}
