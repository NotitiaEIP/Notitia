"""Puts a trained module in a folder with its job description, ready to be handed to the app."""

import argparse
import hashlib
import json
import shutil
import time
from pathlib import Path

from . import board, gguf, store, tasks
from .config import ROOT, hub_settings, load_config
from .jobs import report, result
from .models import resolve, short
from .tasks.appsource import contract_state

PACKAGES = ROOT / "outputs" / "packages"
MODULE_FILES = ("adapter_config.json", "adapter_model.safetensors")
FORMAT = 1

README = """# {name}

Un module LoRA à poser sur **{base}**, entraîné dans l'atelier Notitia le {created}.

## Les postes qu'il tient

{posts}

## Le brancher dans l'app

1. Le moteur local de l'app charge `{base}`, puis le module du dossier `module/`.
2. Pour chaque poste, l'app envoie le prompt système de `fiche.json` (`posts[].system`) : c'est celui de son propre
   code, et le module ne connaît que lui. Le poste « {first} » se branche derrière l'interface `LanguageModel`.
3. Le modèle n'écrit pas son raisonnement : le gabarit de conversation est rendu avec `enable_thinking=False`, et la
   génération est gloutonne (`do_sample=False`, `repetition_penalty=1.05`).
4. Pour vérifier le branchement, envoie `posts[].check.prompt` tel quel au moteur : il doit répondre
   `posts[].check.reply`, au mot près. Un écart veut dire que le gabarit ou le module n'est pas le bon.

Les fichiers de modèle ne vont jamais dans le dépôt de l'app : ce dossier se livre par les stores, ou se copie sur un
téléphone de test.

## L'essayer dans l'app dès maintenant

Sur un PC qui a ce module : `run serve --model {spec} --host 0.0.0.0`, puis donne l'adresse affichée à
`notitia.gateway.url` dans `mobile/local.properties` de l'app. Le build de test écrit alors ses comptes rendus et ses
réponses avec ce module. Android refuse le HTTP en clair par défaut : il faut un tunnel HTTPS, ou l'autoriser dans le
manifeste de debug de l'app.
{phone}"""

PHONE = """
## Le poser sur un téléphone de test

Le module fusionné dans sa base, au format que le cœur charge avec llama.cpp : `{gguf}`.
Le téléphone branché en USB, avec le build de debug de l'app installé. La commande du milieu tient entre doubles
guillemets : sans eux, le téléphone perd les guillemets simples et ne crée pas le dossier.

```
adb push {gguf} /data/local/tmp/
adb shell "run-as com.example.notitia sh -c 'mkdir -p files/models && cp /data/local/tmp/{gguf} files/models/'"
adb shell rm /data/local/tmp/{gguf}
```
"""


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        while block := f.read(8 * 1024 * 1024):
            digest.update(block)
    return digest.hexdigest()


def base_revision(base):
    """The commit of the base model this machine holds: the app must ship the very same weights."""
    from huggingface_hub.constants import HF_HUB_CACHE
    ref = Path(HF_HUB_CACHE) / f"models--{base.replace('/', '--')}" / "refs" / "main"
    return ref.read_text(encoding="utf-8").strip() if ref.exists() else None


def main(argv):
    parser = argparse.ArgumentParser(prog="run package", description=__doc__)
    parser.add_argument("--config", default="configs/prototype.toml")
    parser.add_argument("--model", default="run", metavar="MODELE", help="run, run:<nom> ou adapter:<dossier> (défaut : run)")
    parser.add_argument("--merged", action="store_true",
                        help="ajoute le modèle fusionné, point de départ des formats GGUF (plusieurs Go)")
    parser.add_argument("--gguf", action="store_true",
                        help=f"ajoute le fichier GGUF {gguf.TYPE} que le cœur charge (environ 2 Go)")
    args = parser.parse_args(argv)

    cfg = load_config(args.config)
    model = resolve(args.model, cfg)
    if model["kind"] != "adapter":
        raise SystemExit("On ne prépare pour l'app qu'un module entraîné : run, run:<nom> ou adapter:<dossier>.")
    adapter = Path(model["adapter"])
    if not adapter.is_dir():
        raise SystemExit(f"Module introuvable sur ce disque : {adapter}. Lance d'abord « run train --resume » ou « run unpack ».")
    details = adapter / "notitia_run.json"
    trained = json.loads(details.read_text(encoding="utf-8")) if details.exists() else {}
    roles = trained.get("tasks") or cfg["run"]["tasks"]

    from .local import LocalModel, render
    loaded = LocalModel(model["base"], str(adapter), hub_settings()[1])
    held = board.champions()
    posts = []
    for number, name in enumerate(roles, 1):
        task = tasks.get(name)
        sample = store.examples(name, sample=True)[0]
        user = task.user_prompt(sample["input"])
        prompt, ending = render(loaded.tokenizer, tasks.messages(task, sample))
        reply = loaded.complete(task.SYSTEM, user, task.MAX_NEW_TOKENS)
        marks = board.find(name, model["spec"])
        posts.append({
            "role": name, "title": task.TITLE, "app_file": task.APP_FILE, "contract": contract_state(task),
            "system": task.SYSTEM, "system_sha256": hashlib.sha256(task.SYSTEM.encode("utf-8")).hexdigest(),
            "max_new_tokens": task.MAX_NEW_TOKENS, "champion": held.get(name, {}).get("model") == model["spec"],
            "marks": marks and {"count": marks["count"], "when": marks["when"], "fingerprint": marks["fingerprint"], **marks["metrics"]},
            "check": {"user": user, "prompt": prompt, "reply": reply, "format_problems": task.problems(sample["input"], reply)},
        })
        print(f"{task.TITLE} : réponse de contrôle écrite ({len(reply)} caractères)", flush=True)
        report(number, len(roles))

    name = f"{model['label']}-{time.strftime('%Y%m%d-%H%M')}"
    folder = PACKAGES / name
    (folder / "module").mkdir(parents=True)
    files = []
    for file in MODULE_FILES:
        shutil.copy2(adapter / file, folder / "module" / file)
        files.append({"name": f"module/{file}", "bytes": (adapter / file).stat().st_size, "sha256": sha256(adapter / file)})
    merged = folder / "merged"
    if args.merged or args.gguf:
        # Merging loads the base once more: the model that wrote the checks makes room first.
        del loaded
        gguf.merge(model["base"], str(adapter), merged, hub_settings()[1])
    converted = None
    if args.gguf:
        converted = folder / f"{name}-{gguf.TYPE}.gguf"
        gguf.convert(merged, converted)
        if not args.merged:
            shutil.rmtree(merged)
    fiche = {
        "format": FORMAT, "name": name, "created": time.strftime("%Y-%m-%d %H:%M"),
        "base": {"id": model["base"], "revision": base_revision(model["base"])},
        "module": {"kind": "lora", "files": files},
        "chat": {"thinking": False, "ending": ending, "generation": {"do_sample": False, "repetition_penalty": 1.05}},
        "training": {key: trained.get(key) for key in ("data", "steps", "commit", "finished")},
        "posts": posts,
    }
    if converted:
        fiche["gguf"] = {"name": converted.name, "bytes": converted.stat().st_size, "sha256": sha256(converted),
                         "type": gguf.TYPE, "llama_cpp": gguf.LLAMA_CPP}
    (folder / "fiche.json").write_text(json.dumps(fiche, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    lines = []
    for post in posts:
        marks = post["marks"]
        state = f"note {marks['score'] * 100:.0f} / 100 sur {marks['count']} exemples" if marks else "pas encore noté"
        lines.append(f"- **{post['title']}** (`{post['role']}`) : {state}{', champion' if post['champion'] else ''}.")
    (folder / "LISEZMOI.md").write_text(README.format(
        name=name, base=model["base"], created=fiche["created"], posts="\n".join(lines), first=posts[0]["title"],
        spec=model["spec"], phone=PHONE.format(gguf=converted.name) if converted else ""), encoding="utf-8")
    # Gigabytes once merged: the module and its notes travel alone, the rest is copied as it is.
    archive = shutil.make_archive(str(folder), "zip", folder) if not (args.merged or args.gguf) else None

    print(f"\nDossier prêt : {folder.relative_to(ROOT)}" + (f" (et {Path(archive).name}, à envoyer)" if archive else ""))
    print(f"Base : {short(model['base'])}. Postes : {', '.join(post['title'] for post in posts)}.")
    if converted:
        print(f"GGUF pour le cœur : {converted.name} ({converted.stat().st_size / 1e9:.1f} Go). LISEZMOI.md dit comment "
              "le poser sur un téléphone de test.")
    result({"folder": folder.relative_to(ROOT).as_posix(), "posts": [{k: p[k] for k in ("role", "title", "champion", "marks")} for p in posts]})
