// Brings the 3D stage where the page made room for it: a browser with WebGL, and a visitor who has not asked for less
// motion. Elsewhere the capture of the app stays, and nothing more is downloaded.
export function start(stage) {
  if (!stage?.classList.contains("is-3d")) return;
  const observer = new IntersectionObserver(
    async (entries) => {
      if (!entries.some((entry) => entry.isIntersecting)) return;
      observer.disconnect();
      try {
        const { mount } = await import("./scene.js");
        await mount(stage, stage.dataset.describe);
      } catch {
        stage.classList.remove("is-3d");
      }
    },
    { rootMargin: "50% 0px" },
  );
  observer.observe(stage);
}
