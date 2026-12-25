// Ties the line being read to what was said: the transcript slides to it, and a thread joins the two.
const lerp = (a, b, t) => a + (b - a) * t;

export function threads(desk) {
  const wide = matchMedia("(min-width: 1000px)");
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const items = [...desk.querySelectorAll("[data-source]")];
  const reel = desk.querySelector(".reel");
  const list = reel.querySelector("ol");
  const path = desk.querySelector(".threads path");
  const lines = [...list.children];
  let current;
  let pointed;
  let slid = 0;
  let from = 0;
  let frame = 0;
  let last = 0;

  const line = (item) => list.querySelector(`[data-line="${item.dataset.source}"]`);

  function choose() {
    const middle = innerHeight * 0.42;
    const reading = items.reduce((best, item) => {
      const box = item.getBoundingClientRect();
      const gap = Math.max(box.top - middle, middle - box.bottom, 0);
      return gap < best.gap ? { item, gap } : best;
    }, { gap: Infinity }).item;
    const next = scrollY < 8 ? items[0] : (pointed ?? reading);
    if (next === current) return;
    current = next;
    items.forEach((item) => item.classList.toggle("is-now", item === current));
    const said = line(current);
    lines.forEach((entry) => entry.classList.toggle("is-now", entry === said || entry === said.previousElementSibling));
  }

  // Where the thread leaves the minutes: the right end of the words, not of the column.
  function end(item) {
    const words = item.querySelector(".statement, .task, .lead");
    const range = document.createRange();
    range.selectNodeContents(words);
    const boxes = [...range.getClientRects()];
    const box = boxes.at(-1);
    return { x: box.right + 14, y: box.top + box.height / 2 };
  }

  function draw(snap) {
    const origin = desk.getBoundingClientRect();
    const said = line(current);
    const goal = Math.max(0, said.offsetTop - list.offsetTop + said.offsetHeight / 2 - reel.clientHeight * 0.4);
    slid = snap ? goal : lerp(slid, goal, from);
    list.style.transform = `translateY(${-slid}px)`;
    const a = end(current);
    const target = said.querySelector(".said").getBoundingClientRect();
    const b = { x: target.left - 14, y: target.top + 15 };
    const bend = (b.x - a.x) * 0.55;
    path.setAttribute(
      "d",
      `M${a.x - origin.left} ${a.y - origin.top}C${a.x + bend - origin.left} ${a.y - origin.top} ${b.x - bend - origin.left} ${b.y - origin.top} ${b.x - origin.left} ${b.y - origin.top}`,
    );
    return Math.abs(goal - slid) < 0.5;
  }

  function tick(time) {
    from = 1 - Math.exp(-Math.min(Math.max(time - last, 0), 60) / 90);
    last = time;
    frame = draw(still) ? 0 : requestAnimationFrame(tick);
  }
  function wake() {
    if (!wide.matches) return;
    choose();
    if (frame) return;
    last = performance.now();
    frame = requestAnimationFrame(tick);
  }

  function start() {
    desk.classList.toggle("is-tied", wide.matches);
    list.style.transform = "";
    slid = 0;
    if (!wide.matches) return;
    current = undefined;
    choose();
    draw(true);
  }

  for (const item of items) {
    item.addEventListener("pointerenter", (event) => event.pointerType === "mouse" && ((pointed = item), wake()));
    item.addEventListener("pointerleave", () => ((pointed = undefined), wake()));
    item.addEventListener("focusin", () => ((pointed = item), wake()));
    item.addEventListener("focusout", () => ((pointed = undefined), wake()));
    // Beside the transcript the line is already in view: the link has nowhere else to lead.
    item.querySelector('a[href^="#dit-"]')?.addEventListener("click", (event) => wide.matches && event.preventDefault());
  }
  addEventListener("scroll", wake, { passive: true });
  addEventListener("resize", start);
  start();
}
