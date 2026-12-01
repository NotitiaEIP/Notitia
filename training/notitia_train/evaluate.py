"""Marks models on examples kept out of training: what the app would show, compared with what was expected."""

import argparse
import time

from . import board, store, tasks
from .config import ROOT, evaluation_settings, hub_settings, load_config
from .gateway import GatewayError
from .jobs import report
from .models import completers, resolve
from .tasks import checks


def _marked(task, example, reply):
    score = task.score(example, reply)
    return {"id": example["id"], "reply": reply, "score": score, "checks": checks.run(task, example, score),
            "categories": task.categories(example, score), "words": len(reply.split())}


def mark(model, task, examples, complete, done, total, cases=()):
    """Asks `complete` for each reply, test examples then hand-written cases, and returns the record the
    leaderboard keeps. The marks come from the test examples alone; the cases only add to the behaviour tests."""
    started, marked, writing = time.monotonic(), [], [0.0, 0]
    for example in list(examples) + list(cases):
        clock = time.perf_counter()
        reply = complete(task.SYSTEM, task.user_prompt(example["input"]), task.MAX_NEW_TOKENS)
        writing[0] += time.perf_counter() - clock
        marked.append(_marked(task, example, reply))
        writing[1] += marked[-1]["words"]
        done += 1
        print(f"  {model['label']}, {task.TITLE} {len(marked)}/{len(examples) + len(cases)} : "
              f"{marked[-1]['score']['score'] * 100:.0f} %", flush=True)
        report(done, total, model=model["label"], task=task.TITLE)
    tested, written = marked[:len(examples)], marked[len(examples):]
    return {
        "model": model["spec"], "label": model["label"], "kind": model["kind"], "base": model.get("base"),
        "adapter": model.get("adapter"), "task": task.NAME, "fingerprint": store.fingerprint(list(examples) + list(cases)),
        "count": len(examples), "when": time.strftime("%Y-%m-%d %H:%M:%S"),
        "seconds": round(time.monotonic() - started), "metrics": task.summarize([m["score"] for m in tested]),
        # Measured on this machine, and only as fast as the hardware it ran on.
        "words_per_second": round(writing[1] / writing[0], 1) if writing[0] else None,
        "checks_version": checks.CHECKS_VERSION, "examples": tested, "cases": written,
    }


def missing_references(cfg, task_name, fingerprint):
    """The recipe's references with no marks, holding today's tests, on exactly this set of examples."""
    return [spec for spec in evaluation_settings(cfg)["references"]
            if not board.has_checks(board.find(task_name, spec, fingerprint) or {})]


def mark_all(models, chosen, sets, cases, completers, save=True, skip=()):
    """Marks every model on every chosen task and returns the records, the models of the device first.

    `completers(models)` yields (model, complete). A reference the gateway cannot answer (no key, no credit left, too
    many requests) is told and skipped: the marks of the trained modules are already safe by then.
    """
    total = sum(len(sets[t.NAME]) + len(cases.get(t.NAME, ())) for t in chosen) * len(models)
    saved, done = [], 0
    local = [m for m in models if m["kind"] != "gateway"]
    remote = [m for m in models if m["kind"] == "gateway"]
    for group in (local, remote):
        # A big model runs elsewhere: it is marked on what may leave this computer, and its marks say so.
        given = {name: found if group is local else store.shareable(found) for name, found in sets.items()}
        try:
            for model, complete in completers(group) if group else ():
                for task in chosen:
                    if (model["spec"], task.NAME) in skip:
                        continue
                    try:
                        record = mark(model, task, given[task.NAME], complete, done, total, cases.get(task.NAME, ()))
                    except GatewayError as error:
                        if model["kind"] != "gateway":
                            raise
                        print(f"Référence impossible : {model['label']} ({error})", flush=True)
                        break
                    done += record["count"] + len(record["cases"])
                    if save:
                        board.save(record)
                    saved.append(record)
        # Raised before any reply, when the client is built: without a key, no reference can be marked.
        except GatewayError as error:
            if group is local:
                raise
            print(f"Références impossibles : {error}", flush=True)
    return saved


def default_models(cfg, smoke):
    """The base, and the configuration's own training when there is one: the comparison one usually wants."""
    try:
        resolve("run", cfg, smoke)
    except SystemExit:
        return ["base"]
    return ["base", "run"]


def write_report(saved, test_ratio):
    """The leaderboards, and for each record the replies that lost the most points."""
    stamp = time.strftime("%Y%m%d-%H%M")
    lines = [f"# Évaluation du {time.strftime('%d/%m/%Y à %H:%M')}"]
    for name in sorted({r["task"] for r in saved}):
        task = tasks.get(name)
        lines += ["", f"## {task.TITLE}", ""] + board.table(task, test_ratio)
        for record in (r for r in saved if r["task"] == name):
            worst = sorted(record["examples"], key=lambda e: e["score"]["score"])[:3]
            for marked in (e for e in worst if e["score"]["score"] < 1):
                example = store.get(name, marked["id"])
                lines += ["", f"### {record['label']}, {marked['id']} : {marked['score']['score'] * 100:.0f} %", "",
                          "Attendu :", "", "```text", task.target_text(example["target"]), "```", "",
                          "Écrit par le modèle :", "", "```text", marked["reply"], "```"]
    path = ROOT / "reports" / f"eval-{stamp}.md"
    path.parent.mkdir(exist_ok=True)
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return path


def main(argv):
    parser = argparse.ArgumentParser(prog="run evaluate", description=__doc__)
    parser.add_argument("--config", default="configs/prototype.toml")
    parser.add_argument("--model", action="append", metavar="MODELE",
                        help="base, run, run:<nom>, adapter:<dossier> ou gateway:<alias> ; répète l'option pour en "
                             "noter plusieurs (défaut : base et run)")
    parser.add_argument("--task", action="append", choices=list(tasks.TASKS),
                        help="la fonction à noter ; répète l'option (défaut : celles de l'entraînement)")
    parser.add_argument("--limit", type=int, help="ne note que les premiers exemples de test de chaque fonction")
    parser.add_argument("--smoke", action="store_true", help="note le modèle du test --smoke, sur les exemples écrits à la main")
    parser.add_argument("--references", action="store_true",
                        help="ajoute les gros modèles de repère de la recette qui n'ont pas encore de notes sur ces exemples")
    args = parser.parse_args(argv)

    cfg = load_config(args.config)
    chosen = [tasks.get(name) for name in args.task or cfg["run"]["tasks"]]
    sets, cases = {}, {}
    for task in chosen:
        found = store.examples(task.NAME, sample=args.smoke)
        if not found:
            raise SystemExit(f"Aucun exemple sûr pour « {task.TITLE} » : lance d'abord « run generate --task {task.NAME} ».")
        sets[task.NAME] = store.split(found, cfg["data"]["test_ratio"])[1][:args.limit]
        # The smoke check stays quick: the hand-written samples only.
        cases[task.NAME] = [] if args.smoke else store.cases(task.NAME)
    wanted = [resolve(spec, cfg, args.smoke) for spec in args.model or default_models(cfg, args.smoke)]
    skip = set()
    if args.references and not args.smoke:
        for spec in evaluation_settings(cfg)["references"]:
            model = resolve(spec, cfg)
            if model["spec"] in {m["spec"] for m in wanted}:
                continue
            fresh = [t for t in chosen if spec not in
                     missing_references(cfg, t.NAME, store.fingerprint(store.shareable(sets[t.NAME] + cases[t.NAME])))]
            if len(fresh) == len(chosen):
                print(f"{model['label']} : déjà noté sur ces exemples, ses notes servent telles quelles.")
                continue
            wanted.append(model)
            skip |= {(model["spec"], t.NAME) for t in fresh}
    print(f"{len(wanted)} modèle(s), {', '.join(f'{len(sets[t.NAME])} exemples de {t.TITLE.lower()}' for t in chosen)}"
          f"{f', plus {sum(len(c) for c in cases.values())} cas écrits à la main' if any(cases.values()) else ''}.")

    # The smoke model and the hand-written samples have no place on the leaderboard.
    saved = mark_all(wanted, chosen, sets, cases, lambda group: completers(group, hub_settings()[1]),
                     save=not args.smoke, skip=skip)

    if args.smoke:
        print()
        for record in saved:
            print(f"{record['label']}, {tasks.get(record['task']).TITLE.lower()} : note {record['metrics']['score'] * 100:.0f} %")
        return
    for task in chosen:
        print(f"\n{task.TITLE}")
        print("\n".join(board.table(task, cfg["data"]["test_ratio"])))
    if saved:
        print(f"\nRapport : {write_report(saved, cfg['data']['test_ratio']).relative_to(ROOT)}")
