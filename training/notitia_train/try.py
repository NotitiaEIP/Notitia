"""What models answer on your own text, side by side; the text stays on this machine unless you name a gateway model."""

import argparse
import time
from pathlib import Path

from . import tasks
from .config import hub_settings, load_config
from .evaluate import default_models
from .jobs import report, result
from .models import completers, resolve


def read_text(path):
    try:
        # utf-8-sig: Windows tools often start their UTF-8 files with a BOM.
        text = Path(path).read_text(encoding="utf-8-sig").strip()
    except FileNotFoundError:
        raise SystemExit(f"Fichier introuvable : {path}")
    except UnicodeDecodeError:
        raise SystemExit(f"{path} n'est pas en UTF-8 : réenregistre-le en UTF-8, par exemple avec le Bloc-notes.")
    if not text:
        raise SystemExit(f"{path} est vide.")
    return text


def main(argv):
    parser = argparse.ArgumentParser(prog="run try", description=__doc__)
    parser.add_argument("file", help="fichier texte : une transcription, ou des passages suivis d'une question")
    parser.add_argument("--task", default="minutes", choices=list(tasks.TASKS))
    parser.add_argument("--day", help="jour de la réunion, AAAA-MM-JJ (défaut : aujourd'hui)")
    parser.add_argument("--model", action="append", metavar="MODELE",
                        help="base, run, run:<nom>, adapter:<dossier> ou gateway:<alias> ; répète l'option (défaut : base et run)")
    parser.add_argument("--config", default="configs/prototype.toml")
    parser.add_argument("--smoke", action="store_true", help="essaie le modèle du test --smoke")
    args = parser.parse_args(argv)

    task = tasks.get(args.task)
    try:
        given = task.read_input(read_text(args.file), args.day)
    except ValueError as e:
        raise SystemExit(f"{args.file} : {e}")
    cfg = load_config(args.config)
    wanted = [resolve(spec, cfg, args.smoke) for spec in args.model or default_models(cfg, args.smoke)]
    user = task.user_prompt(given)
    written = []
    for model, complete in completers(wanted, hub_settings()[1]):
        started = time.monotonic()
        reply = complete(task.SYSTEM, user, task.MAX_NEW_TOKENS)
        problems = task.problems(given, reply)
        print(f"\n===== {model['label']} =====\n{reply}\n\n[format "
              + ("respecté]" if not problems else f"à revoir : {', '.join(problems)}]"), flush=True)
        written.append({"model": model["spec"], "label": model["label"], "reply": reply, "problems": problems,
                        "seconds": round(time.monotonic() - started)})
        report(len(written), len(wanted))
        result({"task": task.NAME, "prompt": user, "answers": written})
