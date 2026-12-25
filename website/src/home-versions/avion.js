// The switch that cuts the network of the demonstration, and the two services that try to write the same minutes.
const calm = matchMedia("(prefers-reduced-motion: reduce)");
const PACE = 900;
// How many lines are written when the visitor arrives: enough to see that both work.
const STARTED = 2;

export function avion(flight) {
  const toggle = flight.querySelector("[data-switch]");
  const hint = flight.querySelector("[data-hint]");
  const truth = document.querySelector("[data-truth]");
  const lanes = Object.fromEntries(
    [...flight.querySelectorAll("[data-lane]")].map((element) => [
      element.dataset.lane,
      { element, lines: [...element.querySelectorAll("li")], state: element.querySelector("[data-state]"), written: STARTED },
    ]),
  );
  let away = false;
  let timer = 0;
  let started = false;

  function show() {
    for (const [name, lane] of Object.entries(lanes)) {
      const cut = away && name === "online";
      const done = lane.written === lane.lines.length;
      lane.element.classList.toggle("is-cut", cut && !done);
      lane.lines.forEach((line, index) => line.classList.toggle("is-written", index < lane.written));
      lane.state.textContent = done ? "Compte rendu prêt." : cut ? "Pas de réseau. En attente…" : started ? "Écriture en cours…" : "Réunion en cours.";
    }
  }

  // Nobody is left watching a loop: it writes to the end, then stops.
  function write() {
    clearTimeout(timer);
    timer = setTimeout(() => {
      const able = Object.entries(lanes).filter(([name, lane]) => lane.written < lane.lines.length && !(away && name === "online"));
      for (const [, lane] of able) lane.written++;
      show();
      if (able.length) return write();
      if (away && lanes.online.written < lanes.online.lines.length)
        hint.textContent = "Notitia a fini. L’autre attend toujours le retour du réseau.";
    }, PACE);
  }

  function set(next) {
    away = next;
    started = true;
    toggle.setAttribute("aria-checked", String(away));
    for (const lane of Object.values(lanes)) lane.written = STARTED;
    hint.textContent = away ? "Plus de réseau. Regardez à droite." : "Le réseau est revenu. Les deux écrivent.";
    if (away && matchMedia("(max-width: 759px)").matches) hint.textContent = "Plus de réseau. Regardez plus bas.";
    show();
    write();
  }

  // The night of the flight: the other colours of the page, for as long as it lasts. The visitor's own choice is kept.
  function night() {
    const root = document.documentElement;
    root.dataset.scheme = root.dataset.scheme === "dark" ? "light" : "dark";
  }

  async function change(next) {
    if (next === away) return;
    const apply = () => (night(), set(next));
    if (calm.matches || !document.startViewTransition) return apply();
    const box = toggle.querySelector(".knob").getBoundingClientRect();
    const [x, y] = [box.left + box.width / 2, box.top + box.height / 2];
    const root = document.documentElement;
    root.style.setProperty("--x", `${x}px`);
    root.style.setProperty("--y", `${y}px`);
    root.style.setProperty("--reach", `${Math.hypot(Math.max(x, innerWidth - x), Math.max(y, innerHeight - y))}px`);
    root.classList.add("is-cutting");
    try {
      await document.startViewTransition(apply).finished;
    } finally {
      root.classList.remove("is-cutting");
    }
  }

  function real() {
    truth.textContent = navigator.onLine
      ? "Vous êtes en ligne en ce moment."
      : "Vous êtes hors ligne, et cette page marche encore.";
  }

  toggle.addEventListener("click", () => change(!away));
  addEventListener("offline", () => (real(), change(true)));
  addEventListener("online", real);
  real();
  show();
}
