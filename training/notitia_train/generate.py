"""Made-up examples for a task: the teacher writes them from a plan, a second model checks them."""

import argparse
import re
from concurrent.futures import ThreadPoolExecutor, as_completed

from . import store, tasks
from .config import load_config
from .gateway import Gateway, GatewayError
from .jobs import report
from .tasks.passages import Shelf

SET = "synthetic"


def example_id(task_name, seed, index, focus=None, for_test=False):
    tags = [focus.replace(":", "_")] if focus else []
    tags += ["test"] if for_test else []
    return f"{task_name}-syn-{seed}-{''.join(tag + '-' for tag in tags)}{index:05d}"


def next_seed(task_name):
    """A seed no example of the task was made from yet: each batch then brings new examples."""
    seeds = [int(found.group(1)) for e in store.examples(task_name, statuses=None)
             for found in [re.match(rf"{task_name}-syn-(\d+)-", e["id"])] if found]
    return max(seeds, default=0) + 1


def corpus(test_ratio, for_test=False):
    """The meetings questions are drawn from: never a real one, whose words must not leave this computer, and only
    meetings of the test side for questions kept for the test. `shelves` gives each meeting the passages of its own
    side, so that a question never shows a line of the other."""
    meetings = [e for e in store.examples("minutes") if e["origin"] != "consented"]
    if for_test:
        meetings = [m for m in meetings if store.side(m, test_ratio) == "test"]
    sides = {m["id"]: store.side(m, test_ratio) for m in meetings}
    shelves = {side: Shelf(m for m in meetings if sides[m["id"]] == side) for side in set(sides.values())}
    return {"minutes": meetings, "shelves": {meeting: shelves[side] for meeting, side in sides.items()}}


def finish(task_name, example, meetings, test_ratio, seed, index, focus=None, for_test=False):
    """Names a written example and sets its side: kept for the test when asked, and a question on the side of its
    meeting, so that no line of a test meeting is ever trained on."""
    example["id"] = example_id(task_name, seed, index, focus, for_test)
    source = next((m for m in meetings if m["id"] == (example.get("meta") or {}).get("meeting")), None)
    if for_test:
        example["split"] = "test"
    elif source:
        example["split"] = store.side(source, test_ratio)
    return example


def main(argv):
    parser = argparse.ArgumentParser(prog="run generate", description=__doc__)
    parser.add_argument("--task", default="minutes", choices=list(tasks.TASKS))
    parser.add_argument("--n", type=int, default=50, help="nombre d'exemples nouveaux à écrire (défaut 50)")
    parser.add_argument("--focus", metavar="CIBLAGE", help="plus d'un genre de moment, par exemple dates ou pieges:deja_fait")
    parser.add_argument("--for-test", action="store_true",
                        help="exemples gardés pour le test seulement, jamais pour l'entraînement")
    parser.add_argument("--seed", type=int, help="reprend une génération interrompue (défaut : une graine neuve)")
    # Each example waits on two long answers from the gateway: parallel calls are what makes it fast.
    parser.add_argument("--workers", type=int, default=8, help="appels en parallèle (défaut 8)")
    parser.add_argument("--config", default="configs/prototype.toml")
    args = parser.parse_args(argv)

    task = tasks.get(args.task)
    if args.focus and args.focus not in task.FOCUS:
        raise SystemExit(f"Ciblage inconnu pour « {task.TITLE} » : {args.focus}. Au choix : {', '.join(task.FOCUS)}.")
    cfg = load_config(args.config)
    teacher, ratio = cfg["teacher"], cfg["data"]["test_ratio"]
    seed = args.seed or next_seed(task.NAME)
    known = {e["id"] for e in store.examples(task.NAME, statuses=None)}
    todo = [i for i in range(args.n) if example_id(task.NAME, seed, i, args.focus, args.for_test) not in known]
    meetings = corpus(ratio, args.for_test)
    if task.NAME != "minutes" and not meetings["minutes"]:
        raise SystemExit("Ces exemples se fabriquent à partir des réunions : lance d'abord « run generate --task minutes »"
                         + (" --for-test." if args.for_test else "."))
    gateway = Gateway()
    what = (f", ciblage « {task.FOCUS[args.focus]} »" if args.focus else "") + (", pour le test seulement" if args.for_test else "")
    print(f"{task.TITLE} : {len(todo)} à écrire avec {teacher['model']}, relus par {teacher['verifier']} "
          f"(graine {seed}{what}).")
    print(f"Coût estimé : ≈ {len(todo) * task.COST_PER_EXAMPLE:.3f} $")

    sure = doubtful = failed = 0
    with ThreadPoolExecutor(args.workers) as pool:
        futures = {pool.submit(task.make_example, gateway, teacher, seed, i, meetings, args.focus): i for i in todo}
        for future in as_completed(futures):
            try:
                example = future.result()
            except GatewayError as e:
                print(f"Arrêt : {e}")
                pool.shutdown(cancel_futures=True)
                break
            except ValueError as e:
                failed += 1
                print(f"  exemple {futures[future]} abandonné : {e}")
                continue
            finish(task.NAME, example, meetings["minutes"], ratio, seed, futures[future], args.focus, args.for_test)
            store.add(task.NAME, SET, [example])
            sure += example["status"] == "ok"
            doubtful += example["status"] == "review"
            state = "sûr" if example["status"] == "ok" else "à relire : " + example["checks"]["problems"][0]
            print(f"  {sure + doubtful}/{len(todo)} {example['id']} : {state} (coût cumulé {gateway.cost:.3f} $)")
            report(sure + doubtful + failed, len(todo), sure=sure, review=doubtful, cost=round(gateway.cost, 4))

    print(f"\nTerminé : {sure} sûrs, {doubtful} à relire dans l'atelier, {failed} abandonnés, "
          f"coût {gateway.cost:.3f} $ -> data/{task.NAME}/{SET}.jsonl")
    if args.for_test and sure:
        print("Le jeu de test a changé : les gros modèles de repère seront notés de nouveau au prochain "
              "« run evaluate --references ».")
