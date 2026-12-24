"""Checkpoints shared through a private Hugging Face repo, so anyone can resume the run."""

import json
import re
import shutil
import time
from pathlib import Path

from huggingface_hub import snapshot_download
from huggingface_hub.errors import HfHubHTTPError, RepositoryNotFoundError

# Name the Trainer gives to the checkpoint it pushes with hub_strategy="checkpoint".
HUB_CHECKPOINT = "last-checkpoint"


def checkpoint_step(path):
    state = Path(path) / "trainer_state.json"
    if not state.exists():
        return -1
    return json.loads(state.read_text(encoding="utf-8")).get("global_step", -1)


def pull_hub_checkpoint(repo_id, token, hub_dir):
    # Kept out of the Trainer's output_dir: it uploads that folder at every save, and a stale
    # copy there would overwrite the fresh checkpoint on the hub.
    try:
        snapshot_download(repo_id, allow_patterns=[f"{HUB_CHECKPOINT}/*"], local_dir=hub_dir, token=token)
    except (RepositoryNotFoundError, HfHubHTTPError) as e:
        print(f"Pas de point de sauvegarde récupérable sur {repo_id} ({e.__class__.__name__}).")


def most_advanced(folders):
    folders = [p for p in folders if checkpoint_step(p) >= 0]
    return max(folders, key=checkpoint_step, default=None)


def local_checkpoints(checkpoints_dir):
    return [p for p in Path(checkpoints_dir).glob("checkpoint-*") if re.fullmatch(r"checkpoint-\d+", p.name)]


def set_aside(checkpoints_dir, hub_dir):
    """Puts the checkpoints of an earlier training out of the way of a new one: « --resume » and « run pack » take the
    most advanced, which would be the old one until the new training has gone further."""
    checkpoints_dir = Path(checkpoints_dir)
    if local_checkpoints(checkpoints_dir):
        # Dated, so that a training started twice does not lose the module of the one before.
        name = f"{checkpoints_dir.name}-avant-{time.strftime('%Y%m%d-%H%M%S')}"
        before, copies = checkpoints_dir.with_name(name), 1
        while before.exists():
            copies += 1
            before = checkpoints_dir.with_name(f"{name}-{copies}")
        checkpoints_dir.rename(before)
        print(f"Points de sauvegarde de l'entraînement d'avant rangés dans {before.name}.")
    # Only a copy of what the team repo holds.
    shutil.rmtree(hub_dir, ignore_errors=True)


def trained_adapter(run_dir, repo_id):
    """The trained module: the finished run, the team repo, or a checkpoint received with « run unpack »."""
    final = Path(run_dir) / "final"
    if final.exists():
        return str(final)
    if repo_id:
        return repo_id
    best = most_advanced(local_checkpoints(Path(run_dir) / "checkpoints"))
    return str(best) if best else None


def resume_point(checkpoints_dir, hub_dir, repo_id, token):
    """The most advanced checkpoint, on this machine or on the hub; None to start from scratch."""
    if repo_id:
        pull_hub_checkpoint(repo_id, token, hub_dir)
    best = most_advanced(local_checkpoints(checkpoints_dir) + [Path(hub_dir) / HUB_CHECKPOINT])
    if best:
        print(f"Reprise depuis {best} (étape {checkpoint_step(best)}).")
    else:
        print("Aucun point de sauvegarde trouvé : l'entraînement part de zéro.")
    return best
