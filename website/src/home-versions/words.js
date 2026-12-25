// The scroll writes the minutes: the words are heard, what matters stays, and each kept word flies to the line it proves.
const clamp = (x) => Math.min(1, Math.max(0, x));
const span = (from, to, x) => clamp((x - from) / (to - from));
const ease = (t) => (t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2);
const out = (t) => 1 - (1 - t) ** 3;

const HEARD = [0.02, 0.4];
const DROPPED = [0.43, 0.52];
const FLIGHT = [0.5, 0.84];
const WRITTEN = [0.72, 0.93];

function split(element) {
  const words = element.textContent.trim().split(/\s+/);
  element.textContent = "";
  return words.map((word, index) => {
    const piece = document.createElement("span");
    piece.className = "w";
    piece.textContent = word;
    element.append(piece, index < words.length - 1 ? " " : "");
    return piece;
  });
}

export function words(stage) {
  if (!stage || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  stage.classList.add("is-live");
  const view = stage.querySelector(".view");
  const sheet = stage.querySelector(".sheet");
  const late = [...stage.querySelectorAll(".late")];
  const lines = [...stage.querySelectorAll(".line")].map((line) => ({
    line,
    key: line.dataset.from,
    who: line.querySelector(".who"),
    words: split(line.querySelector(".text")),
  }));
  const spoken = lines.flatMap((line) => line.words);
  const flights = [];
  for (const target of stage.querySelectorAll("[data-to]")) {
    const start = lines.find((line) => line.key === target.dataset.to).words;
    split(target).forEach((word, index) => flights.push({ word, start: start[index], nth: index }));
  }

  function measure() {
    for (const { word } of flights) word.style.transform = "";
    const origin = view.getBoundingClientRect();
    for (const flight of flights) {
      const a = flight.start.getBoundingClientRect();
      const b = flight.word.getBoundingClientRect();
      flight.x = a.left - b.left;
      flight.y = a.top - b.top;
      flight.scale = a.height / b.height;
      flight.order = (a.top - origin.top) / origin.height;
    }
    draw();
  }

  function draw() {
    const box = stage.getBoundingClientRect();
    const p = clamp((52 - box.top) / (box.height - innerHeight + 52));
    const heard = span(...HEARD, p) * (spoken.length + 6);
    const flying = p > FLIGHT[0];
    const dropped = 1 - span(...DROPPED, p);

    spoken.forEach((word, index) => (word.style.opacity = 0.2 + 0.8 * clamp((heard - index) / 6)));
    for (const { line, key, who } of lines) {
      who.style.opacity = dropped;
      if (key) line.style.visibility = flying ? "hidden" : "visible";
      else line.style.opacity = dropped;
    }
    flights.forEach(({ word, x, y, scale, order, nth }) => {
      const begin = order * 0.42 + nth * 0.012;
      const t = ease(span(begin, begin + 0.46, span(...FLIGHT, p)));
      word.style.visibility = flying ? "visible" : "hidden";
      word.style.transform = t < 1 ? `translate(${x * (1 - t)}px, ${y * (1 - t)}px) scale(${scale + (1 - scale) * t})` : "";
    });
    const paper = out(span(0.55, 0.75, p));
    sheet.style.background = `color-mix(in srgb, var(--panel) ${paper * 100}%, transparent)`;
    late.forEach((element, index) => {
      const begin = (index / late.length) * 0.6;
      const t = out(span(begin, begin + 0.4, span(...WRITTEN, p)));
      element.style.opacity = t;
      element.style.translate = `0 ${(1 - t) * 10}px`;
    });
  }

  let frame = 0;
  addEventListener("scroll", () => (frame ||= requestAnimationFrame(() => ((frame = 0), draw()))), { passive: true });
  addEventListener("resize", measure);
  measure();
}
