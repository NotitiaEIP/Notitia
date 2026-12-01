"""Tells what is ready on this machine and what is left to set up."""

import argparse
import platform
import sys
from importlib.metadata import PackageNotFoundError, version

from . import store, tasks
from .config import hub_settings, load_config
from .gateway import Gateway, GatewayError
from .tasks.appsource import contract_state

PACKAGES = ["torch", "transformers", "trl", "peft", "accelerate", "datasets", "bitsandbytes", "huggingface_hub"]
CONTRACTS = {"same": "identique à celui de l'app", "changed": "l'app a changé son prompt : mets la fonction à jour",
             "unknown": "app introuvable autour de training/, rien à comparer"}


def line(ok, label, detail=""):
    print(f"  [{'OK' if ok else '!!'}] {label}" + (f" : {detail}" if detail else ""))
    return ok


def machine():
    """What the workshop shows about this computer: {gpu, vram, can_train}."""
    import torch
    if not torch.cuda.is_available():
        return {"gpu": None, "vram": 0, "can_train": False}
    props = torch.cuda.get_device_properties(0)
    return {"gpu": props.name, "vram": round(props.total_memory / 1024**3, 1), "can_train": True}


def main(argv):
    parser = argparse.ArgumentParser(prog="run check", description=__doc__)
    parser.add_argument("--config", default="configs/prototype.toml")
    args = parser.parse_args(argv)
    cfg = load_config(args.config)

    print("Machine")
    line(True, "Python", f"{platform.python_version()} ({sys.executable})")
    import torch
    can_train = torch.cuda.is_available()
    if can_train:
        props = torch.cuda.get_device_properties(0)
        vram = props.total_memory / 1024**3
        line(True, "GPU", f"{props.name}, {vram:.1f} Go, CUDA {torch.version.cuda}")
        line(torch.cuda.is_bf16_supported(), "Calcul bfloat16")
        line(vram >= 7.5, "Mémoire GPU suffisante pour le prototype", "8 Go conseillés")
    else:
        line(False, "GPU NVIDIA", "aucun : ici on prépare les données, on note et on essaie les modèles, sans entraîner")

    print("\nLibrairies")
    for package in PACKAGES:
        try:
            line(True, package, version(package))
        except PackageNotFoundError:
            line(False, package, "absente : relance install.bat")

    print("\nHugging Face (partage des points de sauvegarde)")
    repo_id, token = hub_settings()
    if token:
        from huggingface_hub import whoami
        try:
            line(True, "Jeton", f"connecté en tant que {whoami(token=token)['name']}")
        except Exception as e:
            line(False, "Jeton", f"refusé ({e.__class__.__name__})")
    else:
        line(False, "Jeton", "HF_TOKEN vide dans .env : partage des points de sauvegarde avec « run pack »")
    line(bool(repo_id), "Dépôt", repo_id or "HF_REPO vide dans .env")

    print("\nGros modèles (génération, relecture et repères)")
    try:
        gateway = Gateway()
        available = gateway.models()
        line(True, "Connexion", f"{gateway.name}, {gateway.base_url}")
        for model in sorted(set(cfg["teacher"].values())):
            line(model in available, f"Modèle {model}", "" if model in available else "non autorisé pour cette clé")
    except GatewayError as e:
        line(False, "Connexion", str(e))

    print("\nFonctions de l'app")
    for task in tasks.TASKS.values():
        state = contract_state(task)
        line(state != "changed", f"{task.TITLE}, prompt", CONTRACTS[state])
        counts = store.counts(task.NAME, cfg["data"]["test_ratio"])
        line(counts["train"] > 0, f"{task.TITLE}, données",
             f"{counts['train']} exemples d'entraînement, {counts['test']} de test, {counts['status']['review']} à relire"
             if counts["total"] else f"aucune : lance « run generate --task {task.NAME} »")

    print("\nÀ suivre : « run studio » ouvre l'atelier dans le navigateur."
          + ("" if can_train else " Le vrai entraînement se fait sur un PC RTX ou une machine louée."))
