"""The workshop: a local web page over the commands, and the API other tools use to bring examples in."""

import argparse
import hashlib
import json
import mimetypes
import re
import shutil
import subprocess
import threading
import time
import webbrowser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlparse

from . import board, bulletin, store, tasks
from .config import ROOT, evaluation_settings, load_config
from .jobs import ACTIVE, Runner
from .models import resolve, runs
from .tasks import checks
from .tasks.appsource import APP_ROOT, contract_state

UI = Path(__file__).parent / "ui"
CONFIGS = ROOT / "configs"
DEFAULT_CONFIG = "configs/prototype.toml"
# The app's own font, read from the app's repo when it is cloned next to this one.
FONTS = APP_ROOT / "mobile" / "shared" / "src" / "commonMain" / "composeResources" / "font"
NAME = re.compile(r"[a-z0-9][a-z0-9-]{1,40}")
# Windows reads these from its registry, where a text editor may have set them to anything.
KINDS = {".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8", ".html": "text/html; charset=utf-8",
         ".ttf": "font/ttf"}
MAX_BODY = 5_000_000


class Refused(Exception):
    """A request the workshop will not serve; its text is shown to the user."""


def machine():
    """The graphics card of this computer, asked from its driver: loading PyTorch for that would take seconds."""
    if shutil.which("nvidia-smi"):
        try:
            out = subprocess.run(["nvidia-smi", "--query-gpu=name,memory.total", "--format=csv,noheader,nounits"],
                                 capture_output=True, text=True, timeout=20).stdout.strip().splitlines()
            if out:
                name, memory = (part.strip() for part in out[0].rsplit(",", 1))
                return {"gpu": name, "vram": round(int(memory) / 1024, 1)}
        except (OSError, ValueError, subprocess.TimeoutExpired):
            pass
    return {"gpu": None, "vram": 0}


def config_path(name):
    """A configuration named by the page -> its path, never outside configs/."""
    path = (ROOT / (name or DEFAULT_CONFIG)).resolve()
    if path.parent != CONFIGS or path.suffix != ".toml" or not path.exists():
        raise Refused(f"Recette inconnue : {name}")
    return path.relative_to(ROOT).as_posix()


def known_task(name):
    if name not in tasks.TASKS:
        raise Refused(f"Fonction inconnue : {name}")
    return tasks.TASKS[name]


def model_choices(cfg):
    """The models the page offers: the base, the trainings found here, the teacher as a yardstick."""
    choices = [resolve("base", cfg)]
    # A run without its tasks predates the workshop: it learnt a format the app no longer uses.
    for run in (run for run in runs() if run["tasks"]):
        choices.append(resolve(f"run:{run['name']}", cfg))
    choices += [resolve(f"gateway:{alias}", cfg) for alias in dict.fromkeys(cfg["teacher"].values())]
    return [{"spec": m["spec"], "label": m["label"], "kind": m["kind"], "base": m.get("base")} for m in choices]


def integer(value, low, high, name):
    try:
        number = int(value)
    except (TypeError, ValueError):
        raise Refused(f"{name} : il faut un nombre entier")
    if not low <= number <= high:
        raise Refused(f"{name} : entre {low} et {high}")
    return number


RECIPE = """# Written by the workshop; edit it there or by hand.

[run]
name = "{name}"
# One module learns every listed task: the app tells them apart by its own system prompt.
tasks = [{tasks}]

[model]
base = "{base}"
max_length = {max_length}

[lora]
r = {r}
alpha = {alpha}
dropout = 0.05

[train]
epochs = {epochs}
learning_rate = {learning_rate}
batch_size = 1
grad_accum = 8
warmup_ratio = 0.05
logging_steps = 5
save_steps = 25
seed = 42

[data]
test_ratio = {test_ratio}

[smoke]
base = "{smoke_base}"
max_length = 2048
max_steps = 3

[evaluation]
references = [{references}]
after_training = {after_training}

[teacher]
model = "{teacher}"
verifier = "{verifier}"
"""


class Workshop:
    def __init__(self):
        self.runner = Runner()
        self.machine = machine()

    # --- What the pages read -----------------------------------------------------------------

    def state(self, query):
        config = config_path(query.get("config"))
        cfg = load_config(ROOT / config)
        ratio = cfg["data"]["test_ratio"]
        held = board.champions()
        posts = []
        for task in tasks.TASKS.values():
            posts.append({"name": task.NAME, "title": task.TITLE, "role": task.ROLE, "contract": contract_state(task),
                          "app_file": task.APP_FILE, "metrics": task.METRICS, "trained": task.NAME in cfg["run"]["tasks"],
                          "counts": store.counts(task.NAME, ratio), "champion": held.get(task.NAME),
                          "rows": board.rows(task.NAME, ratio), "focus": task.FOCUS,
                          "cost_per_example": task.COST_PER_EXAMPLE})
        return {"machine": self.machine, "config": {"path": config, **cfg, "evaluation": evaluation_settings(cfg)},
                "posts": posts, "planned": tasks.PLANNED,
                "recipes": sorted(path.relative_to(ROOT).as_posix() for path in CONFIGS.glob("*.toml")),
                "models": model_choices(cfg), "runs": runs(), "origins": store.ORIGINS,
                "active": [job for job in self.runner.jobs() if job["status"] in ACTIVE]}

    def examples(self, query):
        task = known_task(query.get("task"))
        ratio = load_config(ROOT / config_path(query.get("config")))["data"]["test_ratio"]
        wanted, words = query.get("status") or "all", (query.get("q") or "").lower()
        found = [e for e in store.examples(task.NAME, statuses=None) if wanted in ("all", e.get("status", "ok"))]
        if words:
            found = [e for e in found if words in json.dumps(e, ensure_ascii=False).lower()]
        # What needs someone first.
        order = {"review": 0, "unlabeled": 1, "ok": 2, "rejected": 3}
        found.sort(key=lambda e: (order[e.get("status", "ok")], e["id"]))
        offset = integer(query.get("offset") or 0, 0, 10**6, "offset")
        return {"total": len(found), "items": [
            {"id": e["id"], "status": e.get("status", "ok"), "origin": e["origin"], "set": e["set"],
             "side": store.side(e, ratio), "title": task.title(e),
             "problems": len((e.get("checks") or {}).get("problems") or [])} for e in found[offset:offset + 60]]}

    def example(self, query):
        task = known_task(query.get("task"))
        found = store.get(task.NAME, query.get("id") or "")
        if not found:
            raise Refused("Exemple introuvable")
        return {"example": found, "prompt": task.user_prompt(found["input"]),
                "reference": task.target_text(found["target"]) if found.get("target") else ""}

    def board(self, query):
        task = known_task(query.get("task"))
        ratio = load_config(ROOT / config_path(query.get("config")))["data"]["test_ratio"]
        return {"metrics": task.METRICS, "rows": board.rows(task.NAME, ratio), "champion": board.champions().get(task.NAME)}

    def marks(self, query):
        """The marks of one model, example by example, each with what was expected."""
        task = known_task(query.get("task"))
        record = board.find(task.NAME, query.get("model") or "")
        if not record:
            raise Refused("Ce modèle n'a pas été noté sur cette fonction")
        rival = board.find(task.NAME, query.get("against") or "")
        theirs = {e["id"]: e for e in rival["examples"]} if rival else {}

        def shown(entry):
            found = store.get(task.NAME, entry["id"])
            return {**entry, "title": task.title(found) if found else entry["id"],
                    "case": (found or {}).get("case"),
                    "expected": task.target_text(found["target"]) if found else "",
                    "prompt": task.user_prompt(found["input"]) if found else "",
                    "against": theirs.get(entry["id"])}
        everything = record["examples"] + record.get("cases", [])
        return {"record": {**{key: record.get(key) for key in ("model", "label", "count", "when", "metrics", "seconds",
                                                               "words_per_second")},
                           "has_checks": board.has_checks(record)},
                "examples": sorted((shown(e) for e in record["examples"]), key=lambda e: e["score"]["score"]),
                "cases": [shown(e) for e in record.get("cases", [])],
                "checks": checks.tally(task, everything), "categories": checks.category_totals(task, everything),
                "duel": board.compare(record, rival) if rival else None, "against": rival and rival["label"]}

    def bulletin(self, query):
        """Whether a model is ready for the app, and why."""
        if not query.get("model"):
            raise Refused("Choisis le modèle dont tu veux le bulletin")
        return bulletin.build(query["model"], load_config(ROOT / config_path(query.get("config"))))

    def jobs(self, query):
        return {"jobs": self.runner.jobs()[:40]}

    def job(self, query):
        job = self.runner.job(query.get("id") or "")
        if not job:
            raise Refused("Tâche introuvable")
        return job

    # --- What the pages change ---------------------------------------------------------------

    def review(self, body):
        """Someone looked at an example: keep it, correct it and keep it, or leave it out."""
        task = known_task(body.get("task"))
        action = body.get("action")
        changes = {"accept": {"status": "ok"}, "reject": {"status": "rejected"}}.get(action)
        if action == "correct":
            current = store.get(task.NAME, body.get("id") or "") or {}
            if not current:
                raise Refused("Exemple introuvable")
            try:
                target = task.read_target(body.get("reference") or "", current["input"])
            except ValueError as e:
                raise Refused(f"Référence refusée : {e}")
            # A reference a person wrote: the example is the team's from now on.
            changes = {"status": "ok", "origin": current.get("origin") if current.get("origin") in ("public", "consented") else "team",
                       "target": target, "truth": getattr(task, "truth_from", lambda _: current.get("truth") or {})(target)}
        if not changes:
            raise Refused("Action inconnue")
        try:
            found = store.update(task.NAME, body.get("id") or "", reviewed=time.strftime("%Y-%m-%d"), **changes)
        except ValueError as e:
            raise Refused(str(e))
        if not found:
            raise Refused("Exemple introuvable")
        return {"example": found}

    def add(self, body):
        """An example from elsewhere: pasted in the page, or sent by another tool of the team."""
        task = known_task(body.get("task"))
        text = (body.get("text") or "").strip()
        try:
            given = task.read_input(text, body.get("day") or None)
            target = task.read_target(body["reference"], given) if (body.get("reference") or "").strip() else None
        except ValueError as e:
            raise Refused(str(e))
        origin = body.get("origin") or "team"
        record = {"id": f"{task.NAME}-{origin}-{hashlib.sha1(text.encode('utf-8')).hexdigest()[:10]}", "task": task.NAME,
                  "origin": origin, "input": given, "target": target, "status": "ok" if target else "unlabeled",
                  **{key: body[key] for key in ("license", "consent", "source") if body.get(key)}}
        if target and hasattr(task, "truth_from"):
            record["truth"] = task.truth_from(target)
        set_name = body.get("set") or "imported"
        if not NAME.fullmatch(set_name) or set_name == store.SAMPLE_SET:
            raise Refused("Nom de jeu refusé : minuscules, chiffres et tirets")
        try:
            added = store.add(task.NAME, set_name, [record])
        except ValueError as e:
            raise Refused(str(e))
        return {"id": record["id"], "added": bool(added), "status": record["status"]}

    def promote(self, body):
        task = known_task(body.get("task"))
        done, why = board.promote(task.NAME, body.get("model") or "", bool(body.get("force")))
        return {"done": done, "why": why}

    def recipe(self, body):
        """Writes a training recipe as a file of configs/, the same file « run train --config » reads."""
        name = body.get("name") or ""
        if not NAME.fullmatch(name):
            raise Refused("Nom de recette : minuscules, chiffres et tirets, par exemple notitia-v2")
        chosen = [known_task(task).NAME for task in body.get("tasks") or []]
        if not chosen:
            raise Refused("Choisis au moins une fonction à entraîner")
        base = body.get("base") or ""
        if not re.fullmatch(r"[\w.-]+/[\w.-]+", base):
            raise Refused("Modèle de base : son nom sur Hugging Face, par exemple Qwen/Qwen3-1.7B")
        try:
            learning_rate = float(body.get("learning_rate") or 2e-4)
        except ValueError:
            raise Refused("Taux d'apprentissage : un nombre, par exemple 2e-4")
        if not 1e-6 <= learning_rate <= 1e-2:
            raise Refused("Taux d'apprentissage : entre 1e-6 et 1e-2")
        previous = load_config(ROOT / DEFAULT_CONFIG)
        r = integer(body.get("r") or 16, 4, 128, "Rang du module")
        path = CONFIGS / f"{name}.toml"
        path.write_text(RECIPE.format(
            name=name, tasks=", ".join(f'"{task}"' for task in chosen), base=base,
            max_length=integer(body.get("max_length") or 3072, 512, 32768, "Longueur maximale"), r=r, alpha=2 * r,
            epochs=integer(body.get("epochs") or 2, 1, 20, "Passages"), learning_rate=learning_rate,
            test_ratio=previous["data"]["test_ratio"], smoke_base=previous["smoke"]["base"],
            teacher=previous["teacher"]["model"], verifier=previous["teacher"]["verifier"],
            references=", ".join(f'"{spec}"' for spec in evaluation_settings(previous)["references"]),
            after_training=str(evaluation_settings(previous)["after_training"]).lower()), encoding="utf-8", newline="\n")
        return {"path": path.relative_to(ROOT).as_posix()}

    def start(self, body):
        """Starts a command of the kit: the page never runs anything else than « run ... »."""
        kind = body.get("kind")
        config = config_path(body.get("config"))
        cfg = load_config(ROOT / config)
        offered = {m["spec"] for m in model_choices(cfg)}

        def chosen_models():
            wanted = body.get("models") or []
            if not wanted or not set(wanted) <= offered:
                raise Refused("Choisis au moins un modèle de la liste")
            return [arg for spec in wanted for arg in ("--model", spec)]

        def chosen_tasks():
            return [arg for name in body.get("tasks") or [] for arg in ("--task", known_task(name).NAME)]

        files = None
        if kind == "generate":
            task = known_task(body.get("task"))
            argv = ["generate", "--task", task.NAME, "--n", str(integer(body.get("n"), 1, 5000, "Nombre d'exemples"))]
            # Without a seed, the command takes a new one: each batch brings new examples.
            if body.get("seed"):
                argv += ["--seed", str(integer(body["seed"], 1, 9999, "Graine"))]
            argv += ["--config", config]
            if body.get("focus"):
                if body["focus"] not in task.FOCUS:
                    raise Refused("Ciblage inconnu pour cette fonction")
                argv += ["--focus", body["focus"]]
            if body.get("for_test"):
                argv.append("--for-test")
            title, lane = f"Écrire des exemples de {task.TITLE.lower()}", "light"
        elif kind == "label":
            task = known_task(body.get("task"))
            argv, title, lane = ["label", "--task", task.NAME, "--config", config], f"Étiqueter les exemples de {task.TITLE.lower()}", "light"
        elif kind == "train":
            argv = ["train", "--config", config] + [f"--{flag}" for flag in ("smoke", "resume", "cpu") if body.get(flag)]
            title, lane = ("Tester la chaîne d'entraînement" if body.get("smoke") else f"Entraîner {cfg['run']['name']}"), "heavy"
            if body.get("test_after", evaluation_settings(cfg)["after_training"]):
                return self.chain(title, argv, cfg, config, bool(body.get("smoke")))
        elif kind == "evaluate":
            argv = ["evaluate", "--config", config] + chosen_models() + chosen_tasks()
            if body.get("limit"):
                argv += ["--limit", str(integer(body["limit"], 1, 5000, "Nombre d'exemples"))]
            if body.get("references"):
                argv.append("--references")
            title, lane = "Noter des modèles", "heavy"
        elif kind == "try":
            task = known_task(body.get("task"))
            if not (body.get("text") or "").strip():
                raise Refused("Colle d'abord un texte")
            argv = ["try", "@input.txt", "--task", task.NAME, "--config", config] + chosen_models()
            if re.fullmatch(r"\d{4}-\d{2}-\d{2}", body.get("day") or ""):
                argv += ["--day", body["day"]]
            files, title, lane = {"input.txt": body["text"]}, f"Essayer : {task.TITLE.lower()}", "heavy"
        elif kind == "package":
            argv, title, lane = ["package", "--config", config] + chosen_models()[:2], "Préparer un modèle pour l'app", "heavy"
        elif kind == "serve":
            # Its own lane: it answers until stopped, and must not hold back the trainings and the marks.
            argv = ["serve", "--config", config, "--host", "0.0.0.0"] + chosen_models()[:2]
            title, lane = "Brancher sur l'app de test", "serve"
        elif kind == "check":
            argv, title, lane = ["check", "--config", config], "Vérifier l'installation", "light"
        else:
            raise Refused("Commande inconnue")
        return {"job": self.runner.submit(title, argv, lane, files)}

    def chain(self, title, argv, cfg, config, smoke):
        """A training, then its marks, then its report: each step starts only if the one before ended well."""
        steps = [(title, argv)]
        if smoke:
            # The smoke chain stays on this computer: the hand-written samples, no reference, no report.
            steps.append(("Noter le test de la chaîne", ["evaluate", "--config", config, "--smoke"]))
        else:
            module = f"run:{cfg['run']['name']}"
            steps += [(f"Noter {cfg['run']['name']}", ["evaluate", "--config", config, "--model", module, "--model", "base",
                                                     "--references"]),
                      (f"Bulletin de {cfg['run']['name']}", ["bulletin", "--config", config, "--model", module])]
        chain, after = [], None
        for step_title, step_argv in steps:
            job = self.runner.submit(step_title, step_argv, "heavy", after=after)
            chain.append(job)
            after = job["id"]
        return {"job": chain[0], "chain": [job["id"] for job in chain]}

    def cancel(self, body):
        return {"job": self.runner.cancel(body.get("id") or "")}


GET = {"state", "examples", "example", "board", "marks", "bulletin", "jobs", "job"}
POST = {"review", "add", "promote", "recipe", "start", "cancel"}


def handler(workshop, local_only):
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def send(self, status, body, kind="application/json; charset=utf-8"):
            data = body if isinstance(body, bytes) else json.dumps(body, ensure_ascii=False).encode("utf-8")
            self.send_response(status)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(data)

        def api(self, name, argument):
            try:
                self.send(200, getattr(workshop, name)(argument))
            except Refused as e:
                self.send(400, {"error": str(e)})
            except SystemExit as e:
                self.send(400, {"error": str(e)})
            except Exception as e:
                self.send(500, {"error": f"{e.__class__.__name__} : {e}"})

        def allowed(self):
            # A page of another site must not reach a workshop that listens on this computer only.
            host = (self.headers.get("Host") or "").split(":")[0]
            return not local_only or host in ("127.0.0.1", "localhost")

        def do_GET(self):
            url = urlparse(self.path)
            if not self.allowed():
                return self.send(403, {"error": "hôte refusé"})
            if url.path.startswith("/api/"):
                name = url.path[5:]
                if name not in GET:
                    return self.send(404, {"error": "inconnu"})
                return self.api(name, {key: values[0] for key, values in parse_qs(url.query).items()})
            folder, name = (FONTS, url.path[6:]) if url.path.startswith("/font/") else (UI, url.path.lstrip("/") or "index.html")
            path = (folder / name).resolve()
            if folder not in path.parents or not path.is_file():
                return self.send(404, b"", "text/plain")
            self.send(200, path.read_bytes(), KINDS.get(path.suffix) or mimetypes.guess_type(path.name)[0] or "application/octet-stream")

        def do_POST(self):
            name = urlparse(self.path).path[5:]
            # A plain form of another site cannot set this header: only the workshop's own page can.
            if not self.allowed() or self.headers.get("X-Notitia") != "atelier":
                return self.send(403, {"error": "requête refusée"})
            if not self.path.startswith("/api/") or name not in POST:
                return self.send(404, {"error": "inconnu"})
            length = int(self.headers.get("Content-Length") or 0)
            if length > MAX_BODY:
                return self.send(413, {"error": "texte trop long"})
            try:
                body = json.loads(self.rfile.read(length) or b"{}")
            except ValueError:
                return self.send(400, {"error": "JSON illisible"})
            self.api(name, body)

    return Handler


def main(argv):
    parser = argparse.ArgumentParser(prog="run studio", description=__doc__)
    parser.add_argument("--port", type=int, default=8766)
    parser.add_argument("--host", default="127.0.0.1",
                        help="0.0.0.0 ouvre l'atelier aux autres machines du réseau : à réserver à un réseau de confiance")
    parser.add_argument("--no-browser", action="store_true", help="n'ouvre pas le navigateur")
    args = parser.parse_args(argv)

    server = ThreadingHTTPServer((args.host, args.port), handler(Workshop(), args.host in ("127.0.0.1", "localhost")))
    url = f"http://{'127.0.0.1' if args.host == '0.0.0.0' else args.host}:{args.port}"
    print(f"Atelier Notitia : {url}  (Ctrl+C pour l'arrêter)", flush=True)
    if not args.no_browser:
        threading.Timer(0.5, webbrowser.open, [url]).start()
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print("\nAtelier arrêté. Les tâches en cours continuent ; l'atelier les retrouvera au prochain lancement.")
