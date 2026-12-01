"""References for examples that came without one: two models write them, and they are sure only when both agree."""

import argparse
from concurrent.futures import ThreadPoolExecutor, as_completed

from . import store, tasks
from .config import load_config
from .gateway import Gateway, GatewayError
from .jobs import report

# A reader is not the student: it may be told what the app's prompt leaves to the model.
READER_NOTE = "\n(Write every line in French.)"


def read(gateway, model, task, example):
    return gateway.chat(model, [{"role": "system", "content": task.SYSTEM},
                                {"role": "user", "content": task.user_prompt(example["input"]) + READER_NOTE}],
                        temperature=0, max_tokens=task.MAX_NEW_TOKENS * 2)


def label(gateway, teacher, task, example):
    """The fields to change on an unlabeled example: its reference, and whether someone must still look at it."""
    first, second = (read(gateway, model, task, example) for model in (teacher["verifier"], teacher["model"]))
    try:
        target = task.read_target(second, example["input"])
    except ValueError as e:
        return {"status": "review", "target": None, "checks": {"problems": [f"référence hors format : {e}"],
                                                               "readings": [first, second]}}
    truth = getattr(task, "truth_from", lambda _: example.get("truth") or {})(target)
    agreement = task.score(dict(example, target=target, truth=truth), first)
    changes = {"target": target, "truth": truth, "status": "ok", "checks": {"problems": [], "labelled_by": teacher["model"]}}
    if agreement["score"] < 1:
        changes["status"] = "review"
        changes["checks"] = {"problems": ["les deux modèles n'écrivent pas la même référence"], "readings": [first, second]}
    return changes


def main(argv):
    parser = argparse.ArgumentParser(prog="run label", description=__doc__)
    parser.add_argument("--task", default="minutes", choices=list(tasks.TASKS))
    parser.add_argument("--workers", type=int, default=6, help="appels en parallèle (défaut 6)")
    parser.add_argument("--config", default="configs/prototype.toml")
    args = parser.parse_args(argv)

    task = tasks.get(args.task)
    teacher = load_config(args.config)["teacher"]
    waiting = store.examples(task.NAME, statuses=("unlabeled",))
    # The gateway's models run abroad: a real meeting never goes there, someone writes its reference by hand.
    real = [e for e in waiting if e["origin"] == "consented"]
    waiting = [e for e in waiting if e["origin"] != "consented"]
    if real:
        print(f"{len(real)} vraies réunions laissées de côté : leur référence s'écrit à la main dans l'atelier.")
    if not waiting:
        print("Aucun exemple sans référence.")
        return
    gateway = Gateway()
    print(f"{task.TITLE} : {len(waiting)} exemples à étiqueter par {teacher['model']} et {teacher['verifier']}.")
    sure = doubtful = 0
    with ThreadPoolExecutor(args.workers) as pool:
        futures = {pool.submit(label, gateway, teacher, task, example): example for example in waiting}
        for future in as_completed(futures):
            try:
                changes = future.result()
            except GatewayError as e:
                print(f"Arrêt : {e}")
                pool.shutdown(cancel_futures=True)
                break
            if changes["target"] is None:
                # Without a reference the example stays unlabeled; the problem is kept for whoever opens it.
                changes = {"checks": changes["checks"]}
            store.update(task.NAME, futures[future]["id"], **changes)
            sure += changes.get("status") == "ok"
            doubtful += changes.get("status") != "ok"
            print(f"  {sure + doubtful}/{len(waiting)} {futures[future]['id']} : "
                  f"{'sûr' if changes.get('status') == 'ok' else 'à relire'} (coût cumulé {gateway.cost:.3f} $)")
            report(sure + doubtful, len(waiting), sure=sure, review=doubtful, cost=round(gateway.cost, 4))
    print(f"\nTerminé : {sure} sûrs, {doubtful} à relire dans l'atelier, coût {gateway.cost:.3f} $")
