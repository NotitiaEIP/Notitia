"""Whether a trained module is ready for the app, and why: its marks, its behaviour tests, against the big models."""

import argparse
import time

from . import board, store, tasks
from .config import ROOT, evaluation_settings, load_config
from .models import resolve, size, slug
from .tasks import checks

REPORTS = ROOT / "reports"
STATES = {"pret": "Prêt pour l'app", "pas_pret": "Pas encore prêt", "impossible": "Verdict impossible"}
# The state of a whole module is the worst of its jobs.
WORST_FIRST = ["pas_pret", "impossible", "pret"]
NO_REFERENCE = "aucun gros modèle noté sur ce jeu de test"
STALE = "à renoter : pas encore noté avec les tests de comportement sur le jeu de test actuel"


def _failed(row):
    return row["cases"] - row["passed"]


def _best(check_id, reference_rows):
    """The reference that fails a test least often, or None when no reference has a case for it."""
    found = [row for rows in reference_rows for row in rows
             if row["id"] == check_id and checks.failure_rate(row) is not None]
    return min(found, key=checks.failure_rate, default=None)


def verdict(module_rows, reference_rows, champion_duel):
    """Ready when, on every critical test, the module fails no more often than the best big model, and the champion
    is not clearly ahead of it."""
    if not reference_rows:
        return {"state": "impossible", "reasons": [NO_REFERENCE]}
    reasons = []
    for row in module_rows:
        rate, best = checks.failure_rate(row), _best(row["id"], reference_rows)
        if row["critical"] and rate is not None and best and rate > checks.failure_rate(best):
            reasons.append(f"{row['label']} : {_failed(row)} cas raté{'s' if _failed(row) > 1 else ''} sur {row['cases']} "
                           f"(meilleur gros modèle : {_failed(best)} sur {best['cases']})")
    if champion_duel and champion_duel.get("shared") and champion_duel.get("sure", 0) >= board.SURE_ENOUGH:
        reasons.append(f"Nettement moins bon que le champion ({champion_duel.get('label', 'champion')})")
    return {"state": "pas_pret" if reasons else "pret", "reasons": reasons}


def _usable(task_name, spec, fingerprint):
    record = board.find(task_name, spec, fingerprint)
    return record if record and board.has_checks(record) else None


def _score_row(record, cfg):
    model = resolve(record["model"], cfg)
    return {"model": record["model"], "label": record["label"], "kind": record["kind"],
            "score": record["metrics"]["score"], "parameters": size(model, cfg)["parameters"]}


def _post(task, model, cfg):
    marked_on = store.test_set(task.NAME, cfg["data"]["test_ratio"])
    # The big models never see the real meetings: their marks are on the rest of the same set.
    fingerprint, shared = store.fingerprint(marked_on), store.fingerprint(store.shareable(marked_on))
    record = _usable(task.NAME, model["spec"], shared if model["kind"] == "gateway" else fingerprint)
    post = {"task": task.NAME, "title": task.TITLE, "stale": record is None}
    if not record:
        return {**post, "verdict": {"state": "impossible", "reasons": [STALE]}, "scores": [], "checks": [],
                "cases": [], "categories": [], "worst": [], "words_per_second": None}

    marked = record["examples"] + record.get("cases", [])
    references = [r for spec in evaluation_settings(cfg)["references"] if spec != model["spec"]
                  for r in [_usable(task.NAME, spec, shared)] if r]
    reference_rows = [checks.tally(task, r["examples"] + r["cases"]) for r in references]
    held = board.champions().get(task.NAME)
    duel = None
    if held and held["model"] != model["spec"]:
        rival = board.find(task.NAME, held["model"])
        duel = rival and {**board.compare(rival, record), "label": held["label"]}
    rows = checks.tally(task, marked)

    base = _usable(task.NAME, f"base:{model['base']}", fingerprint) if model["kind"] == "adapter" else None
    shown = []
    for row in rows:
        best = _best(row["id"], reference_rows)
        shown.append({**row, "best_reference": best and {"failed": _failed(best), "cases": best["cases"]}})
    # What failed first, the tests against invention first, the tests with nothing to see last.
    shown.sort(key=lambda row: (row["passed"] == row["cases"], not row["critical"], row["cases"] == 0))

    worst = []
    for entry in sorted(record["examples"], key=lambda e: e["score"]["score"])[:3]:
        example = store.get(task.NAME, entry["id"])
        if entry["score"]["score"] < 1 and example:
            worst.append({"id": entry["id"], "title": task.title(example), "expected": task.target_text(example["target"]),
                          "reply": entry["reply"], "score": entry["score"]["score"]})
    written = []
    for entry in record.get("cases", []):
        example = store.get(task.NAME, entry["id"])
        written.append({"id": entry["id"], "case": (example or {}).get("case", entry["id"]),
                        "passed": all(ok for cases in entry["checks"].values() for ok, _ in cases)})
    return {**post, "verdict": verdict(rows, reference_rows, duel),
            "scores": [_score_row(r, cfg) for r in [record] + ([base] if base else []) + references],
            "checks": shown, "cases": written, "categories": checks.category_totals(task, marked), "worst": worst,
            "words_per_second": record.get("words_per_second"), "when": record["when"]}


def build(model_spec, cfg, task_names=None):
    """Everything the report of one model shows, job by job of the app."""
    model = resolve(model_spec, cfg)
    posts = [_post(tasks.get(name), model, cfg) for name in task_names or cfg["run"]["tasks"]]
    speeds = [post["words_per_second"] for post in posts if post["words_per_second"]]
    states = [post["verdict"]["state"] for post in posts]
    state = next(s for s in WORST_FIRST if s in states)
    reasons = [f"{post['title']} : {reason}" for post in posts for reason in post["verdict"]["reasons"]
               if post["verdict"]["state"] == state]
    return {"model": model["spec"], "label": model["label"], "kind": model["kind"],
            "when": max((post.get("when", "") for post in posts), default=""), "size": size(model, cfg),
            "words_per_second": round(sum(speeds) / len(speeds), 1) if speeds else None,
            "verdict": {"state": state, "reasons": reasons}, "posts": posts}


def _billions(parameters):
    return f"{parameters / 1e9:.1f} milliards de paramètres".replace(".", ",") if parameters else "taille inconnue"


def _megabytes(count):
    return f"{count / 1e6:.0f} Mo" if count < 1e9 else f"{count / 1e9:.1f} Go".replace(".", ",")


def markdown(found):
    """The report as Markdown, in the order of the workshop's page."""
    lines = [f"# Bulletin : {found['label']}", ""] + ([f"Notes du {found['when']}.", ""] if found["when"] else [])
    lines += [f"## {STATES[found['verdict']['state']]}", ""]
    lines += [f"- {reason}" for reason in found["verdict"]["reasons"]] or ["Aucun test critique en défaut."]
    measured = found["size"]
    lines += ["", "## Taille", "", f"- Base : {_billions(measured['parameters'])}"]
    if measured["module_bytes"]:
        lines.append(f"- Module : {_megabytes(measured['module_bytes'])}")
    if measured["quantized_bytes"]:
        lines.append(f"- Sur un téléphone, en 4 bits : ≈ {_megabytes(measured['quantized_bytes'])} (estimation)")
    if found["words_per_second"]:
        lines.append(f"- Vitesse : {found['words_per_second']:.0f} mots par seconde, sur cette machine")
    for post in found["posts"]:
        lines += ["", f"## {post['title']} : {STATES[post['verdict']['state']]}", ""]
        if post["stale"]:
            lines += [f"{STALE[0].upper()}{STALE[1:]}.", "", "Commande : `run evaluate --model "
                      f"{found['model']} --task {post['task']} --references`"]
            continue
        lines += [f"- {reason}" for reason in post["verdict"]["reasons"]]
        lines += ["", "### Notes", "", "| Modèle | Note | Paramètres |", "| --- | --- | --- |"]
        lines += [f"| {s['label']} | {s['score'] * 100:.0f} % | {_billions(s['parameters'])} |" for s in post["scores"]]
        lines += ["", "### Tests de comportement", "", "| Test | Réussis | Meilleur gros modèle |", "| --- | --- | --- |"]
        for row in post["checks"]:
            name = row["label"] + (" (critique)" if row["critical"] else "")
            passed = "aucun cas" if not row["cases"] else f"{row['passed']} / {row['cases']}" + (
                " (peu de cas)" if row["few"] else "")
            best = row["best_reference"]
            reference = f"{best['failed']} ratés sur {best['cases']}" if best else "–"
            lines.append(f"| {name} | {passed} | {reference} |")
        if post["cases"]:
            lines += ["", "### Cas écrits à la main", ""]
            lines += [f"- {'réussi' if case['passed'] else 'raté'} : {case['case']}" for case in post["cases"]]
        if post["categories"]:
            lines += ["", "### Erreurs par type", ""]
            lines += [f"- {c['label']} : {c['count']}" + (f" (cibler : `run generate --task {post['task']} --focus "
                                                         f"{c['focus']}`)" if c["focus"] else "")
                      for c in post["categories"]]
        for worst in post["worst"]:
            lines += ["", f"### {worst['title']} : {worst['score'] * 100:.0f} %", "", "Attendu :", "", "```text",
                      worst["expected"], "```", "", "Écrit par le modèle :", "", "```text", worst["reply"], "```"]
    return "\n".join(lines) + "\n"


def main(argv):
    parser = argparse.ArgumentParser(prog="run bulletin", description=__doc__)
    parser.add_argument("--config", default="configs/prototype.toml")
    parser.add_argument("--model", required=True, metavar="MODELE", help="run, run:<nom>, adapter:<dossier>, base ou gateway:<alias>")
    parser.add_argument("--task", action="append", choices=list(tasks.TASKS),
                        help="la fonction à juger ; répète l'option (défaut : celles de l'entraînement)")
    args = parser.parse_args(argv)
    found = build(args.model, load_config(args.config), args.task)
    REPORTS.mkdir(parents=True, exist_ok=True)
    path = REPORTS / f"bulletin-{slug(found['model'])}-{time.strftime('%Y%m%d-%H%M')}.md"
    path.write_text(markdown(found), encoding="utf-8")
    print(f"{found['label']} : {STATES[found['verdict']['state']]}")
    for reason in found["verdict"]["reasons"]:
        print(f"  {reason}")
    print(f"Bulletin : {path.relative_to(ROOT) if path.is_relative_to(ROOT) else path}")
