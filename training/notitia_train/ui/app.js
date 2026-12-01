// The workshop's page. No framework and no build step: the server sends this file as it is.

const main = document.getElementById("main");
const side = document.getElementById("side");
const toastBox = document.getElementById("toast");

let state = null;
const view = {
  page: "accueil", task: "minutes", status: "review", query: "", example: null, model: null, against: "",
  jobId: null, tryJob: null, panel: null, config: localStorage.getItem("notitia-config") || "",
  report: null, generate: null, marksTab: "replies", trainJob: null,
};

// --- Small tools ---------------------------------------------------------------------------

function h(tag, attributes, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attributes || {})) {
    if (value === false || value == null) continue;
    if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
    else if (key === "class") node.className = value;
    else if (key === "html") node.innerHTML = value;
    else if (key in node && key !== "list") node[key] = value;
    else node.setAttribute(key, value === true ? "" : value);
  }
  node.append(...children.flat(Infinity).filter((child) => child !== false && child != null)
    .map((child) => (child.nodeType ? child : document.createTextNode(String(child)))));
  return node;
}

// Like replaceChildren, but lists are spread and what is absent is skipped.
function fill(node, ...children) {
  node.textContent = "";
  node.append(...children.flat(Infinity).filter((child) => child !== false && child != null));
}

function icon(path) {
  return h("span", { html: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${path}</svg>` }).firstChild;
}

async function call(path, body) {
  const options = body === undefined ? {} : {
    method: "POST", body: JSON.stringify(body), headers: { "Content-Type": "application/json", "X-Notitia": "atelier" },
  };
  const response = await fetch(path, options);
  const data = await response.json();
  if (!response.ok) throw new Error(data.error || `Erreur ${response.status}`);
  return data;
}

function get(name, query) {
  const params = new URLSearchParams({ ...(view.config ? { config: view.config } : {}), ...(query || {}) });
  return call(`/api/${name}?${params}`);
}

function post(name, body) {
  return call(`/api/${name}`, { ...(view.config ? { config: view.config } : {}), ...body });
}

let toastTimer;
// `action` is [label, what it does]: the message then stays longer, and can be clicked.
function toast(text, action) {
  fill(toastBox, text, action ? h("button", { class: "button plain", onclick: () => { toastBox.classList.remove("shown"); action[1](); } }, action[0]) : null);
  toastBox.classList.toggle("actionable", Boolean(action));
  toastBox.classList.add("shown");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => toastBox.classList.remove("shown"), action ? 10000 : 4000);
}

async function attempt(action, done) {
  try {
    const value = await action();
    if (done) toast(typeof done === "function" ? done(value) : done);
    return value;
  } catch (error) {
    toast(error.message);
    return null;
  }
}

const percent = (value) => (value == null ? "–" : `${Math.round(value * 100)} %`);
const shown = (value, kind) => (value == null ? "–" : kind === "percent" ? percent(value) : value.toFixed(2).replace(".", ","));
const plural = (count, one, many) => `${count} ${count > 1 ? many || one + "s" : one}`;
const postOf = (name) => state.posts.find((p) => p.name === name);
const STATUS = { ok: ["Sûr", "good"], review: ["À relire", "warn"], unlabeled: ["Sans référence", "accent"], rejected: ["Écarté", ""] };
const JOB = { waiting: ["Après l'étape d'avant", ""], queued: ["En attente", ""], running: ["En cours", "accent"], left: ["En cours", "accent"],
  done: ["Terminée", "good"], ended: ["Terminée", ""], failed: ["Échec", "bad"], cancelled: ["Arrêtée", "warn"], interrupted: ["Interrompue", "warn"] };
const MOVING = ["waiting", "queued", "running", "left"];
const VERDICT = { pret: ["Prêt pour l'app", "good"], pas_pret: ["Pas encore prêt", "bad"], impossible: ["Verdict impossible", ""] };
const decimal = (value, digits) => value.toFixed(digits).replace(".", ",");
const billions = (count) => (count ? `${decimal(count / 1e9, 1)} Md` : "–");
const bytes = (count) => (count == null ? "–" : count < 1e9 ? `${Math.round(count / 1e6)} Mo` : `${decimal(count / 1e9, 1)} Go`);
const modelOf = (job) => job.argv[job.argv.indexOf("--model") + 1];

const badge = (pair) => h("span", { class: `badge ${pair[1]}` }, pair[0]);
const command = (text) => h("code", { class: "command" }, text);

function tabs(choices, selected, pick) {
  return h("div", { class: "tabs", role: "tablist" }, choices.map(([value, label, count]) =>
    h("button", { role: "tab", "aria-selected": String(value === selected), onclick: () => pick(value) },
      label, count != null ? h("span", { class: "n" }, count) : null)));
}

function taskTabs() {
  return tabs(state.posts.map((p) => [p.name, p.title]), view.task, (name) => {
    Object.assign(view, { task: name, example: null, model: null, against: "" });
    render();
  });
}

function field(label, attributes) {
  const input = h(attributes.rows ? "textarea" : attributes.options ? "select" : "input", { class: "field", ...attributes, options: undefined },
    (attributes.options || []).map(([value, text]) => h("option", { value, selected: value === attributes.value }, text)));
  return [h("label", {}, label, input), input];
}

function chips(models, checked) {
  const boxes = models.map((model) => [model.spec, h("input", { type: "checkbox", checked: checked(model) })]);
  const node = h("div", { class: "chips" }, models.map((model, index) =>
    h("label", { class: "chip" }, boxes[index][1], h("span", {}, model.label, model.kind === "gateway" ? h("small", {}, "en ligne") : null))));
  return [node, () => boxes.filter(([, box]) => box.checked).map(([spec]) => spec)];
}

// The base and the trainings of this machine; the old format and the smoke test only on request.
const usual = (model) => model.kind !== "gateway" && !/smoke/.test(model.spec);

function meter(value, interval, accent) {
  return h("div", { class: `meter ${accent ? "accent" : ""}`, title: interval ? `Entre ${percent(interval[0])} et ${percent(interval[1])} sur d'autres exemples` : "" },
    interval && h("span", { class: "range", style: `left:${interval[0] * 100}%;width:${(interval[1] - interval[0]) * 100}%` }),
    h("i", { style: `width:${Math.max(0, Math.min(1, value)) * 100}%` }));
}

function timed(text) {
  // The app's transcript: the time of each line stays quiet, the words are what one reads.
  const pre = h("pre", { class: "read" });
  for (const line of text.split("\n")) {
    const match = line.match(/^(\[[\d:]+\])\s(.*)$/);
    pre.append(match ? h("span", {}, h("span", { class: "time" }, match[1] + " "), match[2], "\n") : line + "\n");
  }
  return pre;
}

function header(title, subtitle, ...right) {
  return h("div", { class: "head" }, h("div", {}, h("h1", {}, title), h("p", {}, subtitle)), right);
}

function go(page, changes) {
  Object.assign(view, { page }, changes || {});
  history.replaceState(null, "", `#${page}`);
  render();
  window.scrollTo(0, 0);
}

// --- Side bar ------------------------------------------------------------------------------

const PAGES = [
  ["accueil", "Accueil", '<path d="M3 11l9-7 9 7"/><path d="M5 10v10h14V10"/>', null],
  ["donnees", "Données", '<ellipse cx="12" cy="6" rx="8" ry="3"/><path d="M4 6v6c0 1.7 3.6 3 8 3s8-1.3 8-3V6"/><path d="M4 12v6c0 1.7 3.6 3 8 3s8-1.3 8-3v-6"/>', "1"],
  ["entrainer", "Entraîner", '<path d="M13 3 5 14h6l-1 7 8-11h-6z"/>', "2"],
  ["noter", "Noter", '<path d="M5 21V10"/><path d="M12 21V4"/><path d="M19 21v-7"/>', "3"],
  ["essayer", "Essayer", '<path d="M7 5v14l12-7z"/>', null],
  ["taches", "Tâches", '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>', null],
];

function renderSide() {
  const waiting = state.posts.reduce((sum, p) => sum + p.counts.status.review, 0);
  const running = state.active.find((job) => job.status === "running") || state.active[0];
  const here = view.page === "bulletin" ? "noter" : view.page;
  const nav = ([name, label, path, step]) => h("button", { class: "nav", "aria-current": name === here ? "page" : false, onclick: () => go(name) },
    icon(path), label,
    name === "donnees" && waiting ? h("span", { class: "count", title: "À relire" }, waiting)
      : name === "taches" && state.active.length ? h("span", { class: "pulse", title: "Une tâche tourne" })
        : null);
  fill(side,
    h("div", { class: "brand" }, h("i"), "Notitia", h("small", {}, "Atelier")),
    PAGES.slice(0, 4).map(nav), h("div", { class: "sep" }), PAGES.slice(4).map(nav),
    running ? h("button", { class: "activity", onclick: () => go("taches", { jobId: running.id }) },
      h("div", { class: "row", style: "gap:8px" }, h("span", { class: "pulse" }), h("span", { class: "tertiary" }, "En cours")),
      h("strong", {}, running.title),
      running.progress && running.progress.total ? meter(running.progress.done / running.progress.total, null, true) : null) : null,
    h("div", { class: "machine", style: running ? "" : "margin-top:auto" },
      state.machine.gpu ? `${state.machine.gpu} · peut entraîner` : "Pas de carte NVIDIA · entraînement ailleurs"));
}

// --- Accueil -------------------------------------------------------------------------------

function nextStep(p) {
  if (p.contract === "changed") return ["Le prompt de l'app a changé", "À mettre à jour avant d'entraîner.", null];
  if (p.counts.status.review) return [`${plural(p.counts.status.review, "exemple")} à relire`, "Garder ou écarter.", ["Relire", () => go("donnees", { task: p.name, status: "review", example: null })]];
  if (p.counts.train < 100) return ["Pas assez d'exemples", `${p.counts.train} sur 100 au moins.`, ["Générer", () => go("donnees", { task: p.name, status: "ok", panel: "generate" })]];
  if (!p.rows.length) return ["Jamais noté", "Noter la base donne le plancher.", ["Noter", () => go("noter", { task: p.name, panel: "mark" })]];
  if (!p.rows.some((row) => row.kind === "adapter")) return ["Prêt à entraîner", "Les données sont là.", ["Entraîner", () => go("entrainer")]];
  if (!p.champion) return ["Un module à promouvoir", "S'il bat la base, il prend le poste.", ["Voir les notes", () => go("noter", { task: p.name })]];
  return ["Prêt pour l'app", `Champion : ${p.champion.label}.`, ["Préparer", () => go("entrainer")]];
}

function steps() {
  const sure = state.posts.reduce((sum, p) => sum + p.counts.train + p.counts.test, 0);
  const review = state.posts.reduce((sum, p) => sum + p.counts.status.review, 0);
  const finished = state.runs.filter((run) => run.finished && run.tasks && !/smoke/.test(run.name));
  const adapters = state.posts.flatMap((p) => p.rows.filter((row) => row.kind === "adapter"));
  const best = adapters.sort((a, b) => b.metrics.score - a.metrics.score)[0];
  const champions = state.posts.filter((p) => p.champion).length;
  const done = [sure >= 100 && !review, finished.length > 0, Boolean(best), champions === state.posts.length];
  const next = done.indexOf(false);
  const card = (index, page, label, value, sub, changes) => h("button", {
    class: `step-card ${done[index] ? "done" : ""} ${index === next ? "next" : ""}`, onclick: () => go(page, changes),
  }, h("span", { class: "n" }, h("b", {}, done[index] ? "✓" : index + 1), label), h("span", { class: "value" }, value), h("span", { class: "sub" }, sub));
  return h("div", { class: "steps" },
    card(0, "donnees", "Données", sure, review ? `${review} à relire` : "exemples sûrs"),
    card(1, "entrainer", "Entraîner", finished.length || "–", finished.length ? finished[finished.length - 1].name : "aucun module"),
    card(2, best ? "bulletin" : "noter", "Noter", best ? percent(best.metrics.score) : "–", best ? `meilleur : ${best.label} · son bulletin` : "aucun module noté",
      best ? { report: best.model } : null),
    card(3, "entrainer", "Vers l'app", `${champions}/${state.posts.length}`, "postes avec un champion"));
}

function renderAccueil() {
  const first = state.posts.map((p) => [p, nextStep(p)]).find(([, step]) => step[2]);
  fill(main, h("div", { class: "page" },
    header("Accueil", "Chaque poste de l'app, de ses données à son modèle."),
    steps(),
    first ? h("div", { class: "next-up", style: "margin-top:16px" },
      h("div", { class: "grow" }, h("strong", {}, `${first[0].title} : ${first[1][0].toLowerCase()}`), h("span", { class: "secondary" }, first[1][1])),
      h("button", { class: "button main", onclick: first[1][2][1] }, first[1][2][0])) : null,
    h("div", { class: "section" }, h("h2", {}, "Postes"),
      h("div", { class: "card flush" }, state.posts.map((p) => {
        const best = p.rows.find((row) => row.champion) || p.rows.find((row) => row.kind === "adapter");
        const [title, detail, action] = nextStep(p);
        return h("div", { class: "post" },
          h("div", {}, h("div", { class: "row", style: "gap:8px" }, h("span", { class: `dot ${p.contract === "changed" ? "bad" : "good"}`, title: p.contract === "changed" ? "Prompt différent de l'app" : "Prompt identique à l'app" }), h("h3", {}, p.title)),
            h("p", { class: "tertiary" }, p.role)),
          h("div", { class: "score" }, best ? Math.round(best.metrics.score * 100) : "–", best ? h("small", {}, " /100") : null),
          h("div", {}, h("div", {}, title), h("div", { class: "tertiary" }, `${p.counts.train} pour entraîner · ${p.counts.test} pour le test`)),
          action ? h("button", { class: "button", onclick: action[1] }, action[0]) : h("span", { class: "tertiary" }, detail));
      }))),
    h("div", { class: "section" }, h("h2", {}, "À venir"),
      h("div", { class: "grid" }, state.planned.map((p) => h("div", { class: "card quiet stack tight" },
        h("h3", {}, p.title), h("p", { class: "tertiary" }, p.next)))))));
}

// --- Données -------------------------------------------------------------------------------

async function renderDonnees() {
  const p = postOf(view.task);
  const counts = p.counts;
  const list = h("div", { class: "card flush" });
  const detail = h("div", { class: "stack" });
  const toggle = (name) => { view.panel = view.panel === name ? null : name; render(); };

  fill(main, h("div", { class: "page" },
    header("Données", "Les exemples de chaque poste.", taskTabs()),
    h("div", { class: "card stack" },
      h("div", { class: "row spread" },
        h("div", { class: "facts" },
          h("div", {}, h("b", {}, counts.train), h("span", {}, "pour entraîner")),
          h("div", {}, h("b", {}, counts.test), h("span", {}, "pour le test")),
          h("div", {}, h("b", {}, counts.status.review), h("span", {}, "à relire")),
          h("div", {}, h("b", {}, counts.status.unlabeled), h("span", {}, "sans référence"))),
        h("div", { class: "row" },
          counts.status.unlabeled ? h("button", { class: "button plain", onclick: () => start({ kind: "label", task: view.task }) }, "Étiqueter") : null,
          h("button", { class: "button plain", "aria-expanded": String(view.panel === "import"), onclick: () => toggle("import") }, "Importer"),
          h("button", { class: "button main", "aria-expanded": String(view.panel === "generate"), onclick: () => toggle("generate") }, "Nouvelles données"))),
      view.panel === "generate" ? generatePanel(p) : null,
      view.panel === "import" ? importPanel() : null),
    h("div", { class: "section" },
      h("div", { class: "row spread" },
        tabs([["review", "À relire", counts.status.review], ["unlabeled", "Sans réf.", counts.status.unlabeled], ["ok", "Sûrs", counts.status.ok],
          ["rejected", "Écartés", counts.status.rejected], ["all", "Tous", counts.total]], view.status, (status) => { Object.assign(view, { status, example: null }); render(); }),
        h("input", { class: "field", type: "search", placeholder: "Chercher", value: view.query, style: "width:220px",
          onchange: (event) => { view.query = event.target.value; render(); } })),
      h("div", { class: "split" }, list, detail))));

  const found = await attempt(() => get("examples", { task: view.task, status: view.status, q: view.query }));
  if (!found) return;
  if (!found.items.length) {
    fill(list, h("div", { class: "empty" }, view.status === "review" ? "Rien à relire." : "Aucun exemple ici."));
    return;
  }
  if (!view.example || !found.items.some((item) => item.id === view.example)) view.example = found.items[0].id;
  fill(list, h("div", { class: "list" }, found.items.map((item) =>
    h("button", { class: "pick", "aria-selected": String(item.id === view.example), onclick: () => { view.example = item.id; render(); } },
      h("span", { class: `dot ${STATUS[item.status][1]}` }), h("span", { class: "name" }, item.title),
      item.side === "test" ? h("span", { class: "badge" }, "Test") : null))),
    found.total > found.items.length ? h("p", { class: "tertiary", style: "padding:8px 12px" }, `${found.items.length} sur ${found.total}`) : null);
  showExample(detail);
}

// New examples from the big models: as many as wanted, on one kind of moment if asked, for training or for the test.
function generatePanel(p) {
  const preset = view.generate || {};
  view.generate = null;
  const [countLabel, count] = field("Nombre d'exemples", { type: "number", value: preset.n || 50, min: 1, max: 5000 });
  const [focusLabel, focus] = field("Ciblage", { options: [["", "Aucun"], ...Object.entries(p.focus)], value: preset.focus || "" });
  const [useLabel, use] = field("Usage", { options: [["train", "Pour l'entraînement"], ["test", "Pour le test seulement"]], value: preset.forTest ? "test" : "train" });
  const cost = h("span", { class: "secondary" });
  const note = h("div", { class: "note quiet" }, "Ils iront dans le jeu de test seulement. Le jeu change : les gros modèles de repère seront notés de nouveau, une fois, au prochain test.");
  const line = command("");
  const update = () => {
    const n = Math.max(0, Number(count.value) || 0);
    line.textContent = [`run generate --task ${p.name} --n ${n}`, focus.value && `--focus ${focus.value}`, use.value === "test" && "--for-test"].filter(Boolean).join(" ");
    const dollars = n * p.cost_per_example;
    cost.textContent = `Coût estimé : ≈ ${decimal(dollars, dollars < 0.01 ? 3 : 2)} $`;
    note.hidden = use.value !== "test";
  };
  for (const input of [count, focus, use]) { input.addEventListener("input", update); input.addEventListener("change", update); }
  update();
  return h("div", { class: "stack", style: "border-top:var(--border);padding-top:16px" },
    h("p", { class: "secondary" }, p.name === "minutes" ? "Le professeur écrit de nouvelles réunions d'après un plan, deux modèles les relisent." : "Le professeur écrit de nouvelles questions sur les réunions, un second modèle y répond."),
    h("div", { class: "fields wide" }, countLabel, focusLabel, useLabel),
    note,
    h("div", { class: "row spread" }, cost,
      h("button", { class: "button main", onclick: () => start({ kind: "generate", task: p.name, n: count.value, focus: focus.value || undefined, for_test: use.value === "test" }) }, "Lancer")),
    line);
}

function importPanel() {
  const [textLabel, text] = field(view.task === "minutes" ? "Transcription" : "Passages « [1] Nom : … » puis « Question : … »", { rows: 6, placeholder: view.task === "minutes" ? "[00:12] Karim : on valide le devis…" : "" });
  const [referenceLabel, reference] = field("Référence (facultatif)", { rows: 3, placeholder: view.task === "minutes" ? "SUMMARY: …\nDECISION: décision | 00:12\nACTION: tâche | prénom | AAAA-MM-JJ | 00:34" : "Réponse [1]." });
  const [originLabel, origin] = field("Origine", { options: [["team", "Écrit par l'équipe"], ["public", "Corpus public"], ["consented", "Vraie réunion, avec accord"]], value: "team" });
  const [proofLabel, proof] = field("Licence ou accord", { type: "text", placeholder: "CC BY 4.0, accord-12-11.pdf" });
  const [dayLabel, day] = field("Jour", { type: "date" });
  return h("div", { class: "stack", style: "border-top:var(--border);padding-top:16px" },
    textLabel, referenceLabel,
    h("div", { class: "fields" }, originLabel, proofLabel, view.task === "minutes" ? dayLabel : null),
    h("div", { class: "row spread" },
      h("span", { class: "tertiary" }, "Une vraie réunion reste sur ce PC, hors de Git."),
      h("button", { class: "button main", onclick: async () => {
        const body = { task: view.task, text: text.value, reference: reference.value, origin: origin.value, day: day.value };
        body[origin.value === "consented" ? "consent" : "license"] = proof.value;
        const added = await attempt(() => post("add", body), (value) => (value.added ? "Exemple ajouté" : "Déjà là"));
        if (added) { Object.assign(view, { status: added.status === "ok" ? "ok" : "unlabeled", example: added.id, panel: null }); await load(); }
      } }, "Ajouter")));
}

async function showExample(detail) {
  const found = await attempt(() => get("example", { task: view.task, id: view.example }));
  if (!found) return;
  const example = found.example;
  const checks = example.checks || {};
  // Long lines wrap: count them, so the whole reference shows without scrolling.
  const rows = found.reference.split("\n").reduce((sum, line) => sum + 1 + Math.floor(line.length / 90), 1);
  const [referenceLabel, reference] = field("Réponse attendue", { rows: Math.max(4, rows), value: found.reference });
  const decide = async (action, done) => {
    if (await attempt(() => post("review", { task: view.task, id: example.id, action, reference: reference.value }), done)) { view.example = null; await load(); }
  };
  const traps = (example.truth && example.truth.traps) || [];
  fill(detail,
    h("div", { class: "card stack" },
      h("div", { class: "row spread" }, h("div", { class: "row", style: "gap:8px" }, badge(STATUS[example.status || "ok"]), h("span", { class: "tertiary" }, state.origins[example.origin])),
        h("span", { class: "tertiary" }, example.id)),
      (checks.problems || []).length ? h("ul", { class: "problems" }, checks.problems.map((problem) => h("li", {}, problem))) : null,
      referenceLabel,
      traps.length ? h("p", { class: "tertiary" }, "Pièges à ne pas reprendre : ", traps.map((trap) => trap.text).join(" · ")) : null,
      h("div", { class: "row" },
        h("button", { class: "button main", onclick: () => (reference.value === found.reference ? decide("accept", "Gardé") : decide("correct", "Corrigé et gardé")) }, "Garder"),
        h("button", { class: "button danger", onclick: () => decide("reject", "Écarté") }, "Écarter"),
        h("span", { class: "tertiary" }, "Modifier la réponse la corrige."))),
    (checks.readings || []).length ? h("details", { class: "card" }, h("summary", { class: "toggle" }, "Ce que les deux lecteurs ont compris"),
      h("div", { class: "halves", style: "margin-top:12px" }, checks.readings.map((reading) => h("pre", {}, reading)))) : null,
    h("div", { class: "card stack tight" }, h("span", { class: "label" }, "Envoyé au modèle"), timed(found.prompt)));
}

// --- Entraîner -----------------------------------------------------------------------------

function sparkline(points) {
  if (!points || points.length < 2) return null;
  const values = points.map((point) => point[1]);
  const [low, high] = [Math.min(...values), Math.max(...values)];
  const path = points.map((point, index) => `${index ? "L" : "M"}${(index / (points.length - 1)) * 300},${44 - ((point[1] - low) / (high - low || 1)) * 40}`).join(" ");
  return h("span", { html: `<svg class="spark" viewBox="0 0 300 48" preserveAspectRatio="none" role="img" aria-label="Erreur pendant l'entraînement, de ${values[0].toFixed(2)} à ${values[values.length - 1].toFixed(2)}"><path d="${path}"/></svg>` }).firstChild;
}

// The loss step by step: the curve fills the width as the training goes.
function lossCurve(history) {
  const points = (history || []).filter((point) => point.loss != null);
  if (points.length < 2) return null;
  const [first, last] = [points[0], points[points.length - 1]];
  const total = last.total || last.step;
  const losses = points.map((point) => point.loss);
  const [low, high] = [Math.min(...losses), Math.max(...losses)];
  const x = (step) => ((step / (total || 1)) * 600).toFixed(1);
  const y = (loss) => (140 - ((loss - low) / (high - low || 1)) * 126).toFixed(1);
  const line = points.map((point, index) => `${index ? "L" : "M"}${x(point.step)},${y(point.loss)}`).join(" ");
  return h("div", { class: "stack tight" },
    h("div", { class: "row spread" }, h("h3", {}, "Erreur d'entraînement"), h("span", { class: "tertiary" }, "plus bas = mieux")),
    h("span", { html: `<svg class="curve" viewBox="0 0 600 150" preserveAspectRatio="none" role="img" aria-label="L'erreur passe de ${decimal(first.loss, 2)} à ${decimal(last.loss, 2)}"><line x1="0" y1="140" x2="600" y2="140" vector-effect="non-scaling-stroke"/><line x1="0" y1="77" x2="600" y2="77" vector-effect="non-scaling-stroke"/><line x1="0" y1="14" x2="600" y2="14" vector-effect="non-scaling-stroke"/><path class="area" d="${line} L${x(last.step)},140 L${x(first.step)},140 Z"/><path class="line" d="${line}" vector-effect="non-scaling-stroke"/></svg>` }).firstChild,
    h("div", { class: "row spread tertiary numbers" }, h("span", {}, `${decimal(first.loss, 2)} au départ`), h("span", {}, `${decimal(last.loss, 2)} à l'étape ${last.step}`)));
}

function trainingCard(found, followers) {
  const config = state.config;
  const points = found.history || [];
  const last = points[points.length - 1];
  const progress = found.progress || {};
  const step = last ? last.step : progress.done || 0;
  const total = (last && last.total) || progress.total || 0;
  const moving = MOVING.includes(found.status);
  const smoke = found.argv.includes("--smoke");
  let left = null;
  if (found.status === "running" && points.length > 1 && last.at > points[0].at && step > points[0].step) {
    const seconds = (total - step) / ((step - points[0].step) / (last.at - points[0].at));
    const end = new Date(Date.now() + seconds * 1000);
    left = [`Encore ≈ ${Math.max(1, Math.round(seconds / 60))} min`, `Fin vers ${end.getHours()} h ${String(end.getMinutes()).padStart(2, "0")}`];
  }
  const examples = state.posts.filter((p) => config.run.tasks.includes(p.name)).reduce((sum, p) => sum + p.counts.train, 0);
  const rate = config.run.gpu_cost_per_hour;
  const since = (text) => new Date(text.replace(" ", "T"));
  const cost = rate && found.started ? ((found.ended ? since(found.ended) : new Date()) - since(found.started)) / 3600000 * rate : null;
  const [marks, report] = followers;
  const stage = (job) => (!job ? "" : job.status === "done" ? "done" : ["running", "left"].includes(job.status) ? "now" : MOVING.includes(job.status) ? "" : "bad");
  const trained = found.status === "done" ? "done" : found.status === "running" ? "now" : moving ? "" : "bad";
  const steps = [
    ["Préparer les données", smoke ? "les exemples écrits à la main" : `${examples} exemples sûrs`, step > 0 || found.status === "done" ? "done" : found.status === "running" ? "now" : ""],
    ["Entraîner le module", smoke ? "3 étapes, pour vérifier la chaîne" : `sauvegarde toutes les ${config.train.save_steps} étapes`, step > 0 || !moving ? trained : ""],
    ["Le tester tout seul", !marks ? "non demandé" : smoke ? "sur les exemples écrits à la main" : "notes et tests de comportement, contre la base et les gros modèles", stage(marks)],
    ["Écrire son bulletin", report ? "prêt ou pas prêt, et pourquoi" : smoke ? "pas pour un test rapide" : "non demandé", stage(report)],
  ];
  return h("div", { class: "card stack" },
    h("div", { class: "row spread" },
      h("div", { class: "stack tight" }, h("h3", {}, found.title), command(found.command)),
      h("div", { class: "row" }, badge(JOB[found.status]),
        moving ? h("button", { class: "button danger", onclick: async () => { await attempt(() => post("cancel", { id: found.id }), "Arrêtée"); render(); } }, "Arrêter") : null)),
    found.hint ? h("div", { class: "note" }, found.hint) : null,
    h("div", { class: "live" },
      h("div", { class: "stack" },
        h("div", { class: "row spread" },
          h("div", { class: "big" }, total ? `${Math.round((step / total) * 100)} %` : "–", h("small", {}, total ? ` · étape ${step} / ${total}` : " · chargement du modèle")),
          left ? h("div", { class: "tertiary", style: "text-align:right" }, left[0], h("br"), left[1]) : null),
        meter(total ? step / total : 0, null, true),
        lossCurve(points),
        h("div", { class: "facts" },
          last && last.memory_total ? h("div", {}, h("b", {}, `${decimal(last.memory_used, 0)} / ${decimal(last.memory_total, 0)} Go`), h("span", {}, "mémoire de la carte")) : null,
          last && last.epoch != null && !smoke ? h("div", {}, h("b", {}, `${decimal(last.epoch, 1)} / ${config.train.epochs}`), h("span", {}, "passage sur les données")) : null,
          smoke ? null : h("div", {}, h("b", {}, examples), h("span", {}, "exemples appris")),
          cost != null ? h("div", {}, h("b", {}, `${decimal(cost, 2)} $`), h("span", {}, "coût jusqu'ici")) : null)),
      h("div", { class: "stack tight" }, h("h3", {}, "Ce qui va se passer"),
        h("div", { class: "timeline" }, steps.map(([title, detail, status], index) => h("div", { class: "step" },
          h("span", { class: `step-dot ${status}` }, status === "done" ? "✓" : status === "bad" ? "✗" : index + 1),
          h("div", {}, h("div", {}, title), h("div", { class: "tertiary" }, detail))))),
        report && report.status === "done" ? h("button", { class: "button main", onclick: () => go("bulletin", { report: modelOf(report) }) }, "Voir le bulletin") : null)),
    h("details", { class: "journal" }, h("summary", { class: "toggle" }, "Journal"), h("pre", { style: "margin-top:12px;max-height:320px" }, found.log || "Rien d'écrit pour l'instant.")));
}

// A training and the steps chained after it, followed while one of them moves.
async function showTraining(node, jobId) {
  const [found, listed] = await Promise.all([get("job", { id: jobId }).catch(() => null), get("jobs").catch(() => null)]);
  if (!found || !listed || !node.isConnected) return;
  const followers = [];
  for (let id = found.id, next; (next = listed.jobs.find((job) => job.after === id)); id = next.id) followers.push(next);
  const journal = node.querySelector(".journal");
  fill(node, trainingCard(found, followers));
  if (journal && journal.open) node.querySelector(".journal").open = true;
  if ([found, ...followers].some((job) => MOVING.includes(job.status))) setTimeout(() => { if (node.isConnected) showTraining(node, jobId); }, 3000);
}

function renderEntrainer() {
  const config = state.config;
  const canTrain = Boolean(state.machine.gpu);
  const active = state.active.find((job) => job.argv && job.argv[0] === "train");
  if (active) view.trainJob = active.id;
  const live = h("div", { class: "stack", style: "margin-bottom:16px" });
  const testAfter = h("input", { type: "checkbox", checked: config.evaluation.after_training });
  const train = (body) => start({ kind: "train", ...body, test_after: testAfter.checked });
  const [, recipe] = field("Recette", { "aria-label": "Recette", options: state.recipes.map((path) => [path, path.replace("configs/", "").replace(".toml", "")]), value: config.path });
  recipe.addEventListener("change", () => { view.config = recipe.value; localStorage.setItem("notitia-config", view.config); load(); });
  const [nameLabel, name] = field("Nom", { type: "text", value: config.run.name });
  const [baseLabel, base] = field("Modèle de base", { type: "text", value: config.model.base });
  const [epochsLabel, epochs] = field("Passages", { type: "number", value: config.train.epochs, min: 1, max: 20 });
  const [rateLabel, rate] = field("Taux", { type: "text", value: config.train.learning_rate });
  const [rankLabel, rank] = field("Rang", { type: "number", value: config.lora.r, min: 4, max: 128 });
  const [lengthLabel, length] = field("Longueur max", { type: "number", value: config.model.max_length });
  const [taskChips, chosenTasks] = chips(state.posts.map((p) => ({ spec: p.name, label: p.title })), (p) => config.run.tasks.includes(p.spec));
  const save = async () => {
    const saved = await attempt(() => post("recipe", { name: name.value, base: base.value, epochs: epochs.value, learning_rate: rate.value, r: rank.value,
      max_length: length.value, tasks: chosenTasks() }), "Recette enregistrée");
    if (saved) { view.config = saved.path; localStorage.setItem("notitia-config", view.config); await load(); }
  };
  const examples = state.posts.filter((p) => config.run.tasks.includes(p.name)).reduce((sum, p) => sum + p.counts.train, 0);
  const steps = Math.ceil(examples / 8) * config.train.epochs;
  const finished = state.runs.filter((run) => run.finished);

  fill(main, h("div", { class: "page" },
    header("Entraîner", "Un module pour tous les postes cochés."),
    live,
    h("div", { class: "halves" },
      h("div", { class: "card stack" },
        h("div", { class: "row spread" }, h("h3", {}, "Recette"), h("div", { style: "width:200px" }, recipe)),
        h("div", { class: "fields" }, nameLabel, baseLabel),
        h("div", { class: "stack tight" }, h("span", { class: "label" }, "Postes appris"), taskChips),
        h("div", { class: "fields" }, epochsLabel, rateLabel, rankLabel, lengthLabel),
        h("div", { class: "row" }, h("button", { class: "button", onclick: save }, "Enregistrer"), h("span", { class: "tertiary" }, "Un autre nom crée une autre recette."))),
      h("div", { class: "stack" },
        h("div", { class: "card stack" },
          h("h3", {}, `Lancer ${config.run.name}`),
          h("div", { class: "row spread" },
            h("div", { class: "facts" }, h("div", {}, h("b", {}, examples), h("span", {}, "exemples")), h("div", {}, h("b", {}, `≈ ${steps}`), h("span", {}, "étapes"))),
            h("button", { class: "button plain", onclick: () => go("donnees", { panel: "generate" }) }, "Nouvelles données")),
          canTrain ? null : h("div", { class: "note" }, "Pas de carte NVIDIA ici : lancer la commande sur le PC avec RTX."),
          h("div", { class: "row" },
            h("button", { class: "button main big", disabled: !canTrain, onclick: () => train({}) }, "Entraîner"),
            h("button", { class: "button", disabled: !canTrain, onclick: () => train({ resume: true }) }, "Reprendre"),
            h("button", { class: "button plain", onclick: () => train({ smoke: true }) }, "Test rapide")),
          h("label", { class: "check" }, testAfter, "Tester à la fin : notes, tests de comportement, puis bulletin"),
          command(`run train --config ${config.path}`)),
        h("div", { class: "card stack" },
          h("h3", {}, "Vers l'app"),
          h("p", { class: "secondary" }, "Préparer : un dossier avec le module et sa fiche. Brancher : le build de test l'utilise."),
          finished.length ? h("div", { class: "list" }, finished.map((run) => h("div", { class: "row spread", style: "padding:6px 0" },
            h("span", {}, run.name),
            h("div", { class: "row", style: "gap:4px" },
              h("button", { class: "button plain", onclick: () => start({ kind: "package", models: [`run:${run.name}`] }) }, "Préparer"),
              h("button", { class: "button plain", onclick: () => start({ kind: "serve", models: [`run:${run.name}`] }) }, "Brancher")))))
            : h("p", { class: "tertiary" }, "Aucun entraînement terminé ici.")))),
    h("div", { class: "section" }, h("h2", {}, "Sur ce PC"),
      state.runs.length ? h("div", { class: "grid" }, state.runs.map((run) => h("div", { class: "card stack tight" },
        h("div", { class: "row spread" }, h("h3", {}, run.name), badge(run.finished ? ["Terminé", "good"] : ["Sauvegarde", "warn"])),
        h("p", { class: "tertiary" }, [run.base && run.base.split("/").pop(), run.steps && `${run.steps} étapes`, run.finished_on,
          run.tasks ? run.tasks.map((task) => (postOf(task) || { title: task }).title).join(" + ") : "ancien format"].filter(Boolean).join(" · ")),
        sparkline(run.losses)))) : h("div", { class: "card empty" }, "Aucun entraînement ici."))));
  if (view.trainJob) showTraining(live, view.trainJob);
}

// --- Noter ---------------------------------------------------------------------------------

async function renderNoter() {
  const p = postOf(view.task);
  const table = h("div", { class: "card flush" });
  const detail = h("div", { class: "stack" });
  const [modelChips, chosen] = chips(state.models, usual);
  const [limitLabel, limit] = field("Exemples", { type: "number", min: 1, placeholder: `${p.counts.test} (tous)`, style: "width:140px" });
  const panel = h("details", { class: "card", open: view.panel === "mark" || !p.rows.length },
    h("summary", { class: "toggle" }, "Noter des modèles"),
    h("div", { class: "stack", style: "margin-top:16px" }, modelChips,
      h("div", { class: "row", style: "align-items:flex-end" }, limitLabel,
        h("button", { class: "button main", onclick: () => start({ kind: "evaluate", models: chosen(), limit: limit.value || undefined }) }, "Noter"),
        h("span", { class: "tertiary" }, state.machine.gpu ? "Quelques secondes par exemple." : "Sur ce PC : une minute par exemple. En ligne : quelques secondes."))));
  view.panel = null;

  fill(main, h("div", { class: "page" },
    header("Noter", "Qui fait le mieux, exemple par exemple.", taskTabs()),
    h("div", { class: "stack" }, table, panel, detail)));

  if (!p.rows.length) {
    fill(table, h("div", { class: "empty" }, "Aucun modèle noté.", h("span", { class: "tertiary" }, "Commencer par la base (le plancher) et un modèle en ligne (le plafond).")));
    return;
  }
  if (!view.model || !p.rows.some((row) => row.model === view.model)) view.model = p.rows[0].model;
  const main_ = p.metrics.slice(0, 1);
  const rest = p.metrics.slice(1);
  fill(table, h("div", { class: "table-wrap" }, h("table", {},
    h("thead", {}, h("tr", {}, h("th", {}, "Modèle"), h("th", {}, ""), main_.concat(rest).map(([, label]) => h("th", { class: "num" }, label)))),
    h("tbody", {}, p.rows.map((row) => h("tr", { class: `pickable ${row.model === view.model ? "selected" : ""}`, onclick: () => { view.model = row.model; render(); } },
      h("td", { style: "min-width:200px" }, h("div", { class: "stack", style: "gap:4px" }, h("strong", {}, row.label),
        h("div", { class: "row", style: "gap:6px" }, row.champion ? badge(["Champion", "accent"]) : null, row.kind === "gateway" ? badge(["En ligne", ""]) : null,
          row.current ? null : badge(["Ancien jeu", "warn"]), h("span", { class: "tertiary" }, plural(row.count, "exemple"))))),
      h("td", { style: "width:140px" }, meter(row.metrics.score, row.interval, row.model === view.model)),
      main_.map(([key, , kind]) => h("td", { class: "num" }, h("strong", { style: "font-size:17px" }, shown(row.metrics[key], kind)))),
      rest.map(([key, , kind]) => h("td", { class: "num secondary" }, shown(row.metrics[key], kind)))))))));
  showMarks(detail, p);
}

async function showMarks(detail, p) {
  const found = await attempt(() => get("marks", { task: view.task, model: view.model, against: view.against }));
  if (!found) return;
  const others = p.rows.filter((row) => row.model !== view.model);
  const [againstLabel, against] = field("Comparer avec", { options: [["", "–"], ...others.map((row) => [row.model, row.label])], value: view.against });
  against.addEventListener("change", () => { view.against = against.value; render(); });
  const duel = found.duel;
  const verdict = !duel ? null : !duel.shared ? "Pas d'exemples en commun."
    : `${duel.gap >= 0 ? "+" : ""}${(duel.gap * 100).toFixed(1).replace(".", ",")} points · ${duel.sure >= 0.9 ? "écart sûr" : duel.sure <= 0.1 ? "retard sûr" : "écart incertain"} (${percent(duel.sure)})`;
  const row = p.rows.find((candidate) => candidate.model === view.model);
  const failing = found.examples.filter((entry) => entry.score.score < 1);
  fill(detail,
    h("div", { class: "card row spread" },
      h("div", { class: "stack tight" }, h("h3", {}, found.record.label),
        h("span", { class: "tertiary" }, `${plural(failing.length, "réponse")} imparfaite${failing.length > 1 ? "s" : ""} sur ${found.examples.length} · ${found.record.when}`),
        verdict ? h("span", {}, verdict) : null),
      h("div", { class: "row", style: "align-items:flex-end" }, h("div", { style: "width:220px" }, againstLabel),
        h("button", { class: "button", onclick: () => go("bulletin", { report: view.model }) }, "Bulletin"),
        row.kind === "gateway" ? null : h("button", { class: "button main", disabled: row.champion, onclick: async () => {
          const result = await attempt(() => post("promote", { task: view.task, model: view.model }));
          if (result) { toast(result.done ? `Champion : ${result.why}` : `Refusé : ${result.why}`); await load(); }
        } }, row.champion ? "Champion" : "Promouvoir"))),
    h("div", {}, tabs([["replies", "Réponses", found.examples.length], ["tests", "Tests et erreurs", null]], view.marksTab, (tab) => { view.marksTab = tab; render(); })),
    view.marksTab === "tests" ? testsView(found) : found.examples.map((entry, index) => markCard(entry, found, index)));
}

// Failed first, the tests against invention first, the tests with nothing to see last.
const byConcern = (a, b) => (a.passed === a.cases) - (b.passed === b.cases) || b.critical - a.critical || (a.cases === 0) - (b.cases === 0);

function checkRows(rows, open) {
  return h("div", { class: "tests" }, rows.map((row) => {
    const failed = row.cases - row.passed;
    const best = row.best_reference;
    const line = [
      h("span", { class: !row.cases ? "tertiary" : failed ? "ko" : "ok" }, !row.cases ? "–" : failed ? "✗" : "✓"),
      h("span", {}, row.label),
      badge(row.critical ? ["critique", "bad"] : ["normal", ""]),
      h("span", { class: "tertiary numbers", title: best ? `Meilleur gros modèle : ${best.cases - best.failed} / ${best.cases}` : "" },
        !row.cases ? "aucun cas" : `${row.passed} / ${row.cases}${row.few ? " · peu de cas" : ""}`)];
    if (!failed) return h("div", { class: `test ${row.cases ? "" : "none"}` }, line);
    return h("details", { class: "test-fail" }, h("summary", { class: "test" }, line),
      h("ul", { class: "failures" }, row.failures.map((failure) => h("li", {},
        open ? h("button", { class: "link", onclick: () => open(failure.example) }, failure.example) : h("span", { class: "tertiary" }, failure.example),
        ` : ${failure.reason}`))));
  }));
}

function categoryRows(categories, task) {
  const most = Math.max(...categories.map((category) => category.count));
  return h("div", {}, categories.map((category) => h("div", { class: "cat" },
    h("span", {}, category.label), h("span", { class: "bar" }, h("i", { style: `width:${(category.count / most) * 100}%` })),
    h("span", { class: "tertiary numbers" }, category.count),
    category.focus ? h("button", { class: "button plain", onclick: () => go("donnees", { task, panel: "generate", generate: { focus: category.focus, n: 50 } }) }, "Cibler") : h("span"))));
}

function testsView(found) {
  if (!found.record.has_checks) {
    return h("div", { class: "card stack tight" },
      h("p", { class: "secondary" }, "Ces notes datent d'avant les tests de comportement : notez ce modèle de nouveau pour les voir."),
      h("div", { class: "row" }, h("button", { class: "button main", onclick: () => start({ kind: "evaluate", models: [found.record.model], tasks: [view.task], references: true }) }, "Noter de nouveau")));
  }
  const entries = [...found.examples, ...found.cases];
  const opened = h("div", { class: "stack" });
  const open = (id) => {
    const entry = entries.find((candidate) => candidate.id === id);
    fill(opened, entry ? markCard(entry, found, 0) : null);
    opened.scrollIntoView({ behavior: "smooth", block: "nearest" });
  };
  return h("div", { class: "stack" },
    h("div", { class: "report-grid" },
      h("div", { class: "card" }, h("h3", {}, "Tests de comportement"), checkRows([...found.checks].sort(byConcern), open)),
      h("div", { class: "card" }, h("h3", {}, "Ses erreurs, par type"),
        found.categories.length ? categoryRows(found.categories, view.task) : h("p", { class: "tertiary" }, "Aucune erreur relevée."))),
    opened);
}

function markCard(entry, found, index) {
  const score = entry.score;
  const notes = [...(score.problems || []),
    ...(score.invented || []).map((text) => `En trop : ${text}`), ...(score.missed || []).map((text) => `Oublié : ${text}`),
    ...(score.trapped || []).map((kind) => `Piège : ${kind.replaceAll("_", " ")}`), ...(score.names || []).map((name) => `Nom absent : ${name}`),
    score.owners && score.owners.wrong.length ? `${plural(score.owners.wrong.length, "responsable")} faux` : null,
    score.dues && score.dues.wrong.length ? `${plural(score.dues.wrong.length, "date")} fausse${score.dues.wrong.length > 1 ? "s" : ""}` : null,
    score.dues && (score.dues.invented || []).length ? `${plural(score.dues.invented.length, "date")} inventée${score.dues.invented.length > 1 ? "s" : ""}` : null,
    score.answerable === false && !score.silent ? "A répondu au lieu de se taire" : null,
    score.answerable && score.silent ? "S'est tu au lieu de répondre" : null].filter(Boolean);
  const reply = h("pre", {});
  for (const line of entry.reply.split("\n")) {
    const extra = /^\s*[-*•]?\s*(ACTION|DECISION):/i.test(line) && (score.invented || []).some((text) => line.includes(text));
    reply.append(extra ? h("mark", { class: "extra" }, line) : line, "\n");
  }
  const tone = score.score === 1 ? "good" : score.score >= 0.6 ? "warn" : "bad";
  return h("details", { class: "card", open: score.score < 1 && index < 2 },
    h("summary", { class: "toggle" }, h("span", { class: "row grow", style: "gap:10px" }, h("span", { class: `dot ${tone}` }), h("span", { class: "grow" }, entry.title),
      entry.against ? h("span", { class: "tertiary" }, `${found.against} ${percent(entry.against.score.score)}`) : null,
      badge([percent(score.score), tone]))),
    h("div", { class: "stack", style: "margin-top:14px" },
      notes.length ? h("ul", { class: "problems" }, notes.map((note) => h("li", {}, note))) : null,
      h("div", { class: "halves" },
        h("div", { class: "stack tight" }, h("span", { class: "label" }, "Attendu"), h("pre", {}, entry.expected)),
        h("div", { class: "stack tight" }, h("span", { class: "label" }, found.record.label), reply)),
      entry.against ? h("div", { class: "stack tight" }, h("span", { class: "label" }, found.against), h("pre", {}, entry.against.reply)) : null,
      h("details", {}, h("summary", { class: "tertiary" }, "Voir ce qui a été envoyé"), timed(entry.prompt))));
}

// --- Bulletin ------------------------------------------------------------------------------

function comparison(item) {
  return h("div", { class: "cmp" }, item.scores.map((score, index) => h("div", { class: index ? "" : "me" },
    h("span", { title: score.label }, score.label), h("span", { class: "bar" }, h("i", { style: `width:${score.score * 100}%` })),
    h("em", {}, Math.round(score.score * 100)))));
}

function sizeCard(found) {
  const size = found.size;
  const bigger = found.posts.flatMap((item) => item.scores.slice(1)).filter((score) => score.parameters && size.parameters)
    .sort((a, b) => b.parameters - a.parameters)[0];
  return h("div", { class: "card stack tight" }, h("h3", {}, "Taille"),
    h("div", { class: "facts" },
      h("div", {}, h("b", {}, billions(size.parameters)), h("span", {}, "paramètres")),
      size.module_bytes ? h("div", {}, h("b", {}, bytes(size.module_bytes)), h("span", {}, "le module")) : null,
      size.quantized_bytes ? h("div", {}, h("b", {}, `≈ ${bytes(size.quantized_bytes)}`), h("span", {}, "en 4 bits, estimation")) : null,
      found.words_per_second ? h("div", {}, h("b", {}, `${Math.round(found.words_per_second)} mots/s`), h("span", {}, "sur cette machine")) : null),
    bigger && bigger.parameters > size.parameters
      ? h("div", { class: "note quiet" }, `${bigger.label} fait ${billions(bigger.parameters)} : ${Math.round(bigger.parameters / size.parameters)} fois plus gros.`) : null);
}

function postReport(item, found) {
  if (item.stale) {
    return h("div", { class: "card stack tight" }, h("h3", {}, `${item.title} : à renoter`),
      h("p", { class: "secondary" }, "Ses notes datent d'avant les tests de comportement, ou d'un autre jeu de test."),
      h("div", { class: "row" },
        h("button", { class: "button main", onclick: () => start({ kind: "evaluate", models: [found.model], tasks: [item.task], references: true }) }, "Noter de nouveau"),
        command(`run evaluate --model ${found.model} --task ${item.task} --references`)));
  }
  const tested = item.checks.filter((row) => row.cases);
  const passed = tested.filter((row) => row.passed === row.cases).length;
  return h("div", { class: "stack" },
    h("h2", {}, item.title),
    h("div", { class: "report-grid" },
      h("div", { class: "card" },
        h("div", { class: "row spread" }, h("h3", {}, "Tests de comportement"), badge([`${passed} / ${tested.length} réussis`, passed === tested.length ? "good" : "warn"])),
        checkRows(item.checks)),
      h("div", { class: "stack" },
        h("div", { class: "card stack tight" }, h("h3", {}, "Ses erreurs, par type"),
          item.categories.length ? categoryRows(item.categories, item.task) : h("p", { class: "tertiary" }, "Aucune erreur relevée."),
          item.categories.some((category) => category.focus)
            ? h("div", { class: "note quiet" }, "« Cibler » prépare 50 nouveaux exemples de ce genre ; un nouvel entraînement les apprend ensuite.") : null),
        item.cases.length ? h("div", { class: "card stack tight" }, h("h3", {}, "Cas écrits à la main"),
          item.cases.map((one) => h("div", { class: "row", style: "gap:10px;flex-wrap:nowrap" }, h("span", { class: one.passed ? "ok" : "ko" }, one.passed ? "✓" : "✗"), h("span", {}, one.case)))) : null)),
    item.worst.length ? h("div", { class: "card stack" },
      h("div", { class: "row spread" }, h("h3", {}, item.worst.length > 1 ? `Ses ${item.worst.length} pires réponses` : "Sa pire réponse"),
        h("span", { class: "tertiary" }, "attendu à gauche, écrit par le modèle à droite")),
      item.worst.map((worst) => h("div", { class: "stack tight" },
        h("div", { class: "row spread" }, h("strong", {}, worst.title), badge([percent(worst.score), worst.score >= 0.6 ? "warn" : "bad"])),
        h("div", { class: "halves" }, h("pre", {}, worst.expected), h("pre", {}, worst.reply))))) : null);
}

async function renderBulletin() {
  const body = h("div", { class: "stack" });
  fill(main, h("div", { class: "page" }, body));
  const marked = [...new Map(state.posts.flatMap((p) => p.rows).map((row) => [row.model, row])).values()];
  if (!view.report) view.report = (marked.find((row) => row.kind === "adapter") || marked[0] || {}).model || null;
  if (!view.report) {
    fill(body, header("Bulletin", "Ce qu'un modèle vaut pour l'app, et pourquoi."),
      h("div", { class: "card empty" }, "Aucun modèle noté pour l'instant.", h("button", { class: "button main", onclick: () => go("noter", { panel: "mark" }) }, "Noter un modèle")));
    return;
  }
  const choices = marked.some((row) => row.model === view.report) ? marked : [{ model: view.report, label: view.report }, ...marked];
  const [, pick] = field("Modèle", { "aria-label": "Modèle", options: choices.map((row) => [row.model, row.label]), value: view.report });
  pick.addEventListener("change", () => { view.report = pick.value; render(); });
  const picker = h("div", { class: "picker" }, pick);
  fill(body, header("Bulletin", "Lecture des notes…", picker));
  const found = await attempt(() => get("bulletin", { model: view.report }));
  if (!found || view.page !== "bulletin") return;
  const verdict = VERDICT[found.verdict.state];
  const size = found.size;
  const promote = async () => {
    const said = [];
    for (const item of found.posts.filter((one) => !one.stale)) {
      const result = await attempt(() => post("promote", { task: item.task, model: found.model }));
      if (result) said.push(`${item.title} : ${result.done ? "promu" : "refusé"} (${result.why})`);
    }
    if (said.length) toast(said.join(" · "));
    await load();
  };
  fill(body,
    header(`Bulletin de ${found.label}`,
      [found.when && `Noté le ${found.when.slice(8, 10)}/${found.when.slice(5, 7)}`, size.parameters && `${billions(size.parameters)} de paramètres`,
        size.quantized_bytes && `≈ ${bytes(size.quantized_bytes)} en 4 bits`].filter(Boolean).join(" · "),
      h("div", { class: "row actions" }, picker,
        found.kind === "adapter" ? h("button", { class: "button", onclick: promote }, "Promouvoir") : null,
        h("button", { class: "button", onclick: () => window.print() }, "Exporter en PDF"),
        h("button", { class: "button plain", onclick: () => go("donnees", { panel: "generate" }) }, "Nouvelles données"))),
    h("div", { class: `verdict ${verdict[1]}` }, h("strong", {}, verdict[0]),
      found.verdict.reasons.length ? h("ul", {}, found.verdict.reasons.map((reason) => h("li", {}, reason)))
        : h("span", {}, "Sur chaque test critique, il se trompe aussi peu que le meilleur gros modèle.")),
    h("div", { class: "grid" },
      found.posts.map((item) => h("div", { class: "card" }, h("h3", {}, item.title), item.stale ? h("p", { class: "tertiary" }, "À renoter.") : comparison(item))),
      sizeCard(found)),
    found.posts.map((item) => postReport(item, found)));
}

// --- Essayer -------------------------------------------------------------------------------

function renderEssayer() {
  const p = postOf(view.task);
  const [textLabel, text] = field(view.task === "minutes" ? "Transcription" : "Passages et question",
    { rows: 10, value: sessionStorage.getItem(`notitia-try-${view.task}`) || "",
      placeholder: view.task === "minutes" ? "[00:12] Karim : bon, on valide le devis ?\n[00:20] Sophie : oui, et je l'envoie jeudi." : "[1] Karim : on valide le devis.\n\nQuestion : qu'a-t-on décidé ?" });
  text.addEventListener("input", () => sessionStorage.setItem(`notitia-try-${view.task}`, text.value));
  const [dayLabel, day] = field("Jour", { type: "date", value: new Date().toLocaleDateString("sv-SE") });
  const [modelChips, chosen] = chips(state.models, usual);
  const results = h("div", { class: "stack" });
  fill(main, h("div", { class: "page" },
    header("Essayer", "Un texte, plusieurs modèles, côte à côte.", taskTabs()),
    h("div", { class: "card stack" }, textLabel,
      h("div", { class: "stack tight" }, h("span", { class: "label" }, "Modèles"), modelChips),
      h("div", { class: "row spread", style: "align-items:flex-end" },
        h("div", { class: "row", style: "align-items:flex-end" }, view.task === "minutes" ? dayLabel : null,
          h("span", { class: "tertiary" }, "Le texte reste sur ce PC, sauf pour les modèles en ligne.")),
        h("button", { class: "button main big", onclick: () => start({ kind: "try", task: view.task, text: text.value, day: day.value, models: chosen() }, true) },
          `Essayer : ${p.title.toLowerCase()}`))),
    h("div", { class: "section" }, results)));
  showTry(results);
}

async function showTry(results) {
  if (!view.tryJob || view.page !== "essayer") return;
  const found = await attempt(() => get("job", { id: view.tryJob }));
  if (!found || view.page !== "essayer") return;
  const answers = (found.result && found.result.answers) || [];
  fill(results,
    MOVING.includes(found.status) ? h("div", { class: "card row" }, h("span", { class: "pulse" }),
      found.progress ? `${found.progress.done} sur ${found.progress.total} · le suivant écrit` : "Chargement du modèle…") : null,
    found.status === "failed" ? h("div", { class: "card stack" }, badge(JOB.failed), h("pre", {}, found.log.split("\n").slice(-6).join("\n"))) : null,
    h("div", { class: "grid" }, answers.map((answer) => h("div", { class: "card stack tight" },
      h("div", { class: "row spread" }, h("h3", {}, answer.label), badge(answer.problems.length ? ["Format à revoir", "warn"] : ["Format OK", "good"])),
      h("pre", {}, answer.reply),
      answer.problems.length ? h("ul", { class: "problems" }, answer.problems.map((problem) => h("li", {}, problem))) : null,
      h("span", { class: "tertiary" }, `${answer.seconds} s`)))));
  if (MOVING.includes(found.status)) setTimeout(() => showTry(results), 2000);
}

// --- Tâches --------------------------------------------------------------------------------

async function start(body, quiet) {
  const started = await attempt(() => post("start", body), quiet ? null : "Lancé · à suivre dans Tâches");
  if (!started) return null;
  view.jobId = started.job.id;
  if (body.kind === "try") view.tryJob = started.job.id;
  if (body.kind === "train") view.trainJob = started.job.id;
  await load();
  return started.job;
}

function progressLine(found) {
  const progress = found.progress;
  if (!progress || !progress.total) return null;
  const extras = [progress.loss != null && `erreur ${progress.loss}`, progress.sure != null && `${progress.sure} sûrs, ${progress.review} à relire`,
    progress.cost != null && `${String(progress.cost).replace(".", ",")} $`, progress.model].filter(Boolean).join(" · ");
  return h("div", { class: "stack tight" }, meter(progress.done / progress.total, null, true),
    h("span", { class: "tertiary numbers" }, `${progress.done} / ${progress.total}${extras ? " · " + extras : ""}`));
}

async function renderTaches() {
  const list = h("div", { class: "card flush" });
  const detail = h("div", { class: "stack" });
  fill(main, h("div", { class: "page" },
    header("Tâches", "Ce qui tourne, et son journal."),
    h("div", { class: "split" }, list, detail)));
  const found = await attempt(() => get("jobs"));
  if (!found) return;
  if (!found.jobs.length) {
    fill(list, h("div", { class: "empty" }, "Rien lancé pour l'instant."));
    return;
  }
  if (!view.jobId || !found.jobs.some((item) => item.id === view.jobId)) view.jobId = found.jobs[0].id;
  fill(list, h("div", { class: "list" }, found.jobs.map((item) =>
    h("button", { class: "pick", "aria-selected": String(item.id === view.jobId), onclick: () => { view.jobId = item.id; render(); } },
      MOVING.includes(item.status) ? h("span", { class: "pulse" }) : h("span", { class: `dot ${JOB[item.status][1]}` }),
      h("span", { class: "name" }, item.title, h("br"), h("span", { class: "tertiary" }, item.created.slice(5, 16).replace("-", "/")))))));
  showJob(detail);
}

async function showJob(detail) {
  if (view.page !== "taches") return;
  const found = await attempt(() => get("job", { id: view.jobId }));
  if (!found || view.page !== "taches") return;
  const moving = MOVING.includes(found.status);
  const log = h("pre", { style: "max-height:560px" }, found.log || "Rien d'écrit pour l'instant.");
  fill(detail, h("div", { class: "card stack" },
    h("div", { class: "row spread" }, h("h3", {}, found.title), h("div", { class: "row" }, badge(JOB[found.status]),
      moving ? h("button", { class: "button danger", onclick: async () => { await attempt(() => post("cancel", { id: found.id }), "Arrêtée"); render(); } }, "Arrêter") : null)),
    command(found.command), progressLine(found),
    found.hint ? h("div", { class: "note" }, found.hint) : null,
    found.reason ? h("p", { class: "secondary" }, `Pas lancée : ${found.reason}.`) : null,
    lossCurve(found.history), log));
  log.scrollTop = log.scrollHeight;
  if (moving) setTimeout(() => { if (view.jobId === found.id) showJob(detail); }, 2000);
  else if (state.active.some((item) => item.id === found.id)) load();
}

// --- Start ---------------------------------------------------------------------------------

const RENDER = { accueil: renderAccueil, donnees: renderDonnees, entrainer: renderEntrainer, noter: renderNoter, bulletin: renderBulletin,
  essayer: renderEssayer, taches: renderTaches };

function render() {
  renderSide();
  RENDER[view.page]();
}

async function load() {
  const fresh = await attempt(() => get("state"));
  if (!fresh) return;
  state = fresh;
  if (!state.posts.some((p) => p.name === view.task)) view.task = state.posts[0].name;
  render();
}

// While something runs, the side bar follows it; a page one is typing in is never redrawn.
async function follow() {
  const fresh = await get("state").catch(() => null);
  if (!fresh) return;
  const finished = state.active.length && !fresh.active.length;
  const reports = state.active.filter((job) => job.argv && job.argv[0] === "bulletin" && !fresh.active.some((still) => still.id === job.id));
  state = fresh;
  renderSide();
  for (const job of reports) await openReport(job);
  if (finished && ["accueil", "donnees", "noter", "entrainer"].includes(view.page) && !document.querySelector("textarea:focus, input:focus")) render();
}
setInterval(follow, 4000);

// The end of a chain: its report opens by itself where one follows the training, and is offered elsewhere.
async function openReport(job) {
  const found = await get("job", { id: job.id }).catch(() => null);
  if (!found || found.status !== "done") return;
  if (["entrainer", "taches"].includes(view.page)) go("bulletin", { report: modelOf(found) });
  else toast("Le bulletin est prêt.", ["Voir le bulletin", () => go("bulletin", { report: modelOf(found) })]);
}

window.addEventListener("error", (event) => toast(`Erreur de la page : ${event.message}`));
window.addEventListener("unhandledrejection", (event) => toast(`Erreur de la page : ${event.reason && event.reason.message}`));
if (RENDER[location.hash.slice(1)]) view.page = location.hash.slice(1);
load();
