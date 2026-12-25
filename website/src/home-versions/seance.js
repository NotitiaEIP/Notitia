// Takes notes on a visit, once asked to: how long each part is read, drawn along the page as a voice would be. Nothing
// is kept or sent: it all lives in this script's memory, until the tab closes.
const STEP = 7;
const calm = matchMedia("(prefers-reduced-motion: reduce)");
const clock = (ms) => `${String(Math.floor(ms / 60000)).padStart(2, "0")}:${String(Math.floor(ms / 1000) % 60).padStart(2, "0")}`;
const long = (ms) => {
  const seconds = Math.max(1, Math.round(ms / 1000));
  return seconds < 60 ? `${seconds} s` : `${Math.floor(seconds / 60)} min${seconds % 60 ? ` ${seconds % 60} s` : ""}`;
};
const make = (tag, text, name) => {
  const element = document.createElement(tag);
  if (text) element.textContent = text;
  if (name) element.className = name;
  return element;
};

export function seance(visit) {
  const $ = (name) => document.querySelector(`[data-${name}]`);
  const canvas = visit.querySelector("canvas");
  const context = canvas.getContext("2d");
  const parts = [...visit.querySelectorAll("[data-part]")].map((element) => ({ element, name: element.dataset.part }));
  const buttons = document.querySelectorAll("[data-record]");
  let heard = new Float32Array(Math.ceil(visit.offsetHeight / STEP));
  let notes = null;
  let frame = 0;
  let last = 0;
  let stir = 0;

  // Every place of the page has its own voice, always the same.
  const grain = (i) => 0.35 + 0.65 * Math.abs(Math.sin(i * 12.9898) * 43758.5453 % 1);

  function draw() {
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    const ratio = Math.min(devicePixelRatio, 2);
    if (canvas.width !== Math.round(width * ratio) || canvas.height !== Math.round(height * ratio)) {
      canvas.width = Math.round(width * ratio);
      canvas.height = Math.round(height * ratio);
    }
    const style = getComputedStyle(document.documentElement);
    context.setTransform(ratio, 0, 0, ratio, 0, 0);
    context.clearRect(0, 0, width, height);
    const above = canvas.getBoundingClientRect().top - visit.getBoundingClientRect().top;
    const middle = width / 2;
    const bar = Math.max(2, STEP * 0.36);
    const ink = style.getPropertyValue("--text");
    const faint = style.getPropertyValue("--divider");
    for (let i = Math.floor(above / STEP); i * STEP < above + height; i++) {
      if (i < 0 || i >= heard.length) continue;
      const loud = 1 - Math.exp(-heard[i] / 900);
      const size = Math.max(bar, loud * grain(i) * width * 0.92);
      context.fillStyle = heard[i] > 20 ? ink : faint;
      context.beginPath();
      context.roundRect(middle - size / 2, i * STEP - above, size, bar, bar / 2);
      context.fill();
    }
  }

  const reading = () => {
    const centre = innerHeight * 0.48;
    return parts.find(({ element }) => {
      const box = element.getBoundingClientRect();
      return box.top < centre && box.bottom > centre;
    });
  };

  function tick(now) {
    const passed = Math.min(now - last, 100);
    last = now;
    notes.length += passed;
    stir *= Math.exp(-passed / 380);
    const centre = innerHeight * 0.48 - visit.getBoundingClientRect().top;
    // What is in front of the reader is heard, louder when they move.
    for (let i = Math.max(0, Math.floor((centre - 190) / STEP)); i < Math.min(heard.length, (centre + 190) / STEP); i++) {
      const off = (i * STEP - centre) / 95;
      heard[i] += passed * Math.exp(-off * off) * (0.35 + Math.min(stir, 1.6));
    }
    const part = reading();
    if (part) {
      notes.read.set(part.name, (notes.read.get(part.name) ?? 0) + passed);
      if (part.name !== notes.now) {
        notes.lines.push({ at: notes.length, text: `Vous arrivez à « ${part.name} ».` });
        notes.now = part.name;
      }
    }
    $("clock").textContent = clock(notes.length);
    $("hearing").textContent = part ? part.name : "J’écoute";
    draw();
    frame = requestAnimationFrame(tick);
  }

  function start() {
    if (notes) return stop();
    heard = new Float32Array(Math.ceil(visit.offsetHeight / STEP));
    notes = { began: new Date(), length: 0, read: new Map(), lines: [{ at: 0, text: "Vous lancez l’enregistrement." }], now: "", schemes: 0 };
    $("recorder").hidden = false;
    $("minutes").hidden = true;
    $("invite").hidden = false;
    $("status").textContent = "Enregistrement commencé. Rien n’est envoyé.";
    for (const button of buttons) button.setAttribute("aria-pressed", "true");
    $("record-label").textContent = "Arrêter";
    if (scrollY > visit.offsetHeight - innerHeight * 0.6) scrollTo({ top: 0, behavior: calm.matches ? "auto" : "smooth" });
    last = performance.now();
    frame = requestAnimationFrame(tick);
  }

  function stop() {
    cancelAnimationFrame(frame);
    notes.lines.push({ at: notes.length, text: "Vous arrêtez l’enregistrement." });
    write(notes);
    notes = null;
    $("recorder").hidden = true;
    for (const button of buttons) button.setAttribute("aria-pressed", "false");
    $("record-label").textContent = "Enregistrer ma visite";
    $("status").textContent = "Compte rendu prêt.";
  }

  function item(list, text, from, link) {
    const line = make("li");
    if (link) {
      const anchor = make("a", text);
      anchor.href = link;
      line.append(anchor);
    } else line.append(text);
    if (from) line.append(make("span", from, "from"));
    list.append(line);
  }

  function write({ began, length, read, lines, schemes }) {
    const known = [...read].sort((a, b) => b[1] - a[1]);
    const seen = known.filter(([, ms]) => ms > 1500);
    const missed = parts.filter(({ name }) => !seen.some(([other]) => other === name));
    const first = (name) => lines.find(({ text }) => text.includes(name))?.at ?? 0;
    const time = began.toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" }).replace(":", " h ");
    $("meta").textContent = `${began.toLocaleDateString("fr-FR", { weekday: "long", day: "numeric", month: "long" })} · ${time} · ${long(length)}`;
    $("summary").textContent = seen.length
      ? `Une visite de ${long(length)}. ${seen.length} partie${seen.length > 1 ? "s lues" : " lue"} sur ${parts.length}, en commençant par « ${[...read.keys()][0]} ».`
      : `Une visite de ${long(length)}, trop courte pour en tirer grand-chose. Une réunion en dira plus.`;

    const findings = $("findings");
    findings.replaceChildren();
    if (seen[0]) item(findings, `Le plus long arrêt : « ${seen[0][0]} », ${long(seen[0][1])}.`, `Depuis ${clock(first(seen[0][0]))}`);
    if (seen.length > 1 && !missed.length) item(findings, "Tout a été lu, de la première à la dernière partie.");
    if (schemes) item(findings, `Le mode ${document.documentElement.dataset.scheme === "dark" ? "sombre" : "clair"} a été choisi pendant la visite.`);
    if (!findings.children.length) item(findings, "Rien de décidé pour l’instant.");

    const tasks = $("tasks");
    tasks.replaceChildren();
    item(tasks, "Rejoindre la bêta", "Vous · avant février", new URL("../../beta/", location.href).pathname);
    if (missed[0]) item(tasks, `Lire « ${missed[0].name} »`, "Vous · aujourd’hui", `#${missed[0].element.id}`);

    const transcript = $("transcript");
    transcript.replaceChildren();
    for (const { at, text } of lines) {
      const line = make("li");
      line.append(make("span", clock(at), "time"), make("span", text));
      transcript.append(line);
    }

    // The voice drawn along the page, laid down in the player.
    const wave = $("wave");
    const bars = 110;
    const share = heard.length / bars;
    const loud = Array.from({ length: bars }, (_, i) => heard.slice(i * share, (i + 1) * share).reduce((sum, value) => sum + value, 0) / share);
    wave.replaceChildren(
      ...loud.map((value, i) => {
        const bar = make("i");
        bar.style.height = `${Math.max(4, (1 - Math.exp(-value / 900)) * grain(i) * 100)}%`;
        bar.style.animationDelay = `${i * 5}ms`;
        return bar;
      }),
    );
    $("invite").hidden = true;
    $("minutes").hidden = false;
    $("title").focus({ preventScroll: true });
    document.getElementById("compte-rendu").scrollIntoView({ behavior: calm.matches ? "auto" : "smooth" });
  }

  for (const button of buttons) button.addEventListener("click", start);
  $("stop").addEventListener("click", stop);
  $("again").addEventListener("click", start);
  addEventListener("pointermove", (event) => (stir += Math.hypot(event.movementX, event.movementY) / 260), { passive: true });
  addEventListener("scroll", () => ((stir += 0.09), notes || draw()), { passive: true });
  addEventListener("resize", draw);
  // A tab out of sight is not being read.
  document.addEventListener("visibilitychange", () => (last = performance.now()));
  document.addEventListener("schemechange", () => {
    if (notes) {
      notes.schemes++;
      notes.lines.push({ at: notes.length, text: "Vous changez l’affichage, clair ou sombre." });
    }
    draw();
  });
  draw();
}
