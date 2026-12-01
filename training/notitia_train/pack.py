"""Zip the most advanced checkpoint, to hand it to a colleague without Hugging Face."""

import argparse
import zipfile

from .config import ROOT, load_config
from .hub import checkpoint_step, local_checkpoints, most_advanced


def main(argv):
    parser = argparse.ArgumentParser(prog="run pack", description=__doc__)
    parser.add_argument("--config", default="configs/prototype.toml")
    parser.add_argument("--smoke", action="store_true", help="le point de sauvegarde du test --smoke")
    args = parser.parse_args(argv)

    run_name = load_config(args.config)["run"]["name"] + ("-smoke" if args.smoke else "")
    run_dir = ROOT / "outputs" / run_name
    best = most_advanced(local_checkpoints(run_dir / "checkpoints") + [run_dir / "hub" / "last-checkpoint"])
    if not best:
        raise SystemExit(f"Aucun point de sauvegarde dans {run_dir.relative_to(ROOT)} : entraîne d'abord.")

    step = checkpoint_step(best)
    archive = ROOT / "outputs" / f"{run_name}-etape-{step}.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        for path in best.rglob("*"):
            if path.is_file():
                z.write(path, f"checkpoint-{step}/{path.relative_to(best).as_posix()}")
    print(f"Point de sauvegarde de l'étape {step} : {archive.relative_to(ROOT)} "
          f"({archive.stat().st_size / 1024**2:.0f} Mo)")
    print("Envoie ce fichier (Drive, WeTransfer) ; ton collègue lance « run unpack <fichier> » "
          "puis « run train --resume ».")
