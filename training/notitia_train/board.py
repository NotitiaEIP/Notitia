"""The marks of every model on every task, and the champion of each: a model is promoted only when it beats it."""

import argparse
import json
import random
import time

from . import store, tasks
from .config import ROOT, load_config
from .models import resolve, slug
from .tasks import checks

EVALS = ROOT / "outputs" / "evals"
# In Git: the whole team shares which model holds each job of the app.
CHAMPIONS = ROOT / "registry" / "champions.json"
SURE_ENOUGH = 0.9


def save(record):
    path = EVALS / slug(record["model"]) / f"{record['task']}-{record['fingerprint']}.json"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(record, ensure_ascii=False, indent=1), encoding="utf-8")
    return path


def records(task=None):
    found = [json.loads(path.read_text(encoding="utf-8")) for path in sorted(EVALS.glob("*/*.json"))] if EVALS.exists() else []
    return [r for r in found if task is None or r["task"] == task]


def find(task, model, fingerprint=None):
    """The latest marks of a model on a task, or None; with a fingerprint, only marks taken on exactly that set."""
    mine = [r for r in records(task) if r["model"] == model and fingerprint in (None, r["fingerprint"])]
    return max(mine, key=lambda r: r["when"], default=None)


def has_checks(record):
    """Whether these marks hold today's behaviour tests, or were taken before them."""
    return record.get("checks_version") == checks.CHECKS_VERSION


def rows(task, test_ratio):
    """One line per model for the leaderboard, best first. `current` tells marks taken on today's whole test set."""
    marked_on = store.test_set(task, test_ratio)
    # The big models are marked without the real meetings: on today's set all the same.
    current = {store.fingerprint(marked_on), store.fingerprint(store.shareable(marked_on))}
    latest = {}
    for record in sorted(records(task), key=lambda r: r["when"]):
        latest[record["model"]] = record
    champion = champions().get(task, {}).get("model")
    return sorted(({"model": r["model"], "label": r["label"], "kind": r["kind"], "count": r["count"], "when": r["when"],
                    "metrics": r["metrics"], "interval": interval(r), "current": r["fingerprint"] in current,
                    "champion": r["model"] == champion} for r in latest.values()),
                  key=lambda row: -row["metrics"]["score"])


def _draws(values, draws, seed=0):
    rng = random.Random(seed)
    count = len(values)
    return sorted(sum(rng.choice(values) for _ in range(count)) / count for _ in range(draws))


def interval(record, draws=1000):
    """Where the mark would likely fall on other meetings of the same kind: [low, high] around 95 %."""
    means = _draws([e["score"]["score"] for e in record["examples"]], draws)
    return [means[int(0.025 * draws)], means[int(0.975 * draws)]]


def compare(candidate, reference, draws=2000):
    """How sure it is that `candidate` beats `reference`, on the examples both were marked on."""
    theirs = {e["id"]: e["score"]["score"] for e in reference["examples"]}
    gaps = [e["score"]["score"] - theirs[e["id"]] for e in candidate["examples"] if e["id"] in theirs]
    if not gaps:
        return {"shared": 0}
    means = _draws(gaps, draws)
    return {"shared": len(gaps), "gap": sum(gaps) / len(gaps), "low": means[int(0.025 * draws)],
            "high": means[int(0.975 * draws)], "sure": sum(m > 0 for m in means) / draws}


def champions():
    return json.loads(CHAMPIONS.read_text(encoding="utf-8")) if CHAMPIONS.exists() else {}


def promote(task, model, force=False):
    """Makes `model` the champion of a task if its marks beat the champion's. Returns (done, why)."""
    record = find(task, model)
    if not record:
        return False, "ce modèle n'a pas encore été noté sur cette fonction : lance d'abord « run evaluate »"
    if record["kind"] == "gateway":
        return False, "un modèle de la passerelle ne tourne pas sur l'appareil : il sert de repère, pas de champion"
    held = champions()
    current = held.get(task)
    why = "premier modèle noté sur cette fonction"
    if current and current["model"] != model:
        rival = find(task, current["model"])
        duel = compare(record, rival) if rival else {"shared": 0}
        if duel["shared"] < 5:
            why = "le champion n'a pas été noté sur les mêmes exemples"
            if not force:
                return False, why + " : note-le d'abord sur le jeu de test actuel"
        else:
            why = (f"{duel['gap'] * 100:+.1f} points sur {duel['shared']} exemples communs, "
                   f"sûr à {duel['sure'] * 100:.0f} %")
            if duel["sure"] < SURE_ENOUGH and not force:
                return False, f"pas assez sûr de battre le champion ({why}, il faut {SURE_ENOUGH * 100:.0f} %)"
    held[task] = {"model": model, "label": record["label"], "base": record.get("base"),
                  "version": (current or {}).get("version", 0) + (not current or current["model"] != model),
                  "score": record["metrics"]["score"], "metrics": record["metrics"], "count": record["count"],
                  "fingerprint": record["fingerprint"], "promoted": time.strftime("%Y-%m-%d"), "why": why}
    CHAMPIONS.parent.mkdir(exist_ok=True)
    CHAMPIONS.write_text(json.dumps(held, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return True, why


def shown(value, kind):
    if value is None:
        return "–"
    return f"{value * 100:.0f} %" if kind == "percent" else f"{value:.2f}"


def table(task, test_ratio):
    """The leaderboard of a task as Markdown lines."""
    lines = ["| Modèle | " + " | ".join(label for _, label, _ in task.METRICS) + " | Exemples |",
             "| --- |" + " --- |" * (len(task.METRICS) + 1)]
    for row in rows(task.NAME, test_ratio):
        name = row["label"] + (" (champion)" if row["champion"] else "")
        lines.append(f"| {name} | " + " | ".join(shown(row["metrics"].get(key), kind) for key, _, kind in task.METRICS)
                     + f" | {row['count']}{'' if row['current'] else ' (autre jeu)'} |")
    return lines


def main(argv):
    parser = argparse.ArgumentParser(prog="run board", description=__doc__)
    parser.add_argument("--config", default="configs/prototype.toml")
    parser.add_argument("--promote", metavar="MODELE", help="fait de ce modèle le champion, s'il bat l'actuel")
    parser.add_argument("--task", choices=list(tasks.TASKS), help="la fonction concernée par --promote")
    parser.add_argument("--force", action="store_true", help="promeut même sans battre le champion")
    args = parser.parse_args(argv)
    cfg = load_config(args.config)

    if args.promote:
        model = resolve(args.promote, cfg)["spec"]
        for name in [args.task] if args.task else cfg["run"]["tasks"]:
            done, why = promote(name, model, args.force)
            print(f"{tasks.get(name).TITLE} : {'promu' if done else 'refusé'} ({why})")
        return
    for task in tasks.TASKS.values():
        print(f"\n{task.TITLE}")
        print("\n".join(table(task, cfg["data"]["test_ratio"])) if records(task.NAME) else "  aucun modèle noté")
